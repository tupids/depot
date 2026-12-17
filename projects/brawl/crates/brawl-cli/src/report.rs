//! Problems with rules shown as snippets of the nix files they were written in.

/// The text of the attribute nix places at `start`: the wrong value inside it, or its name. Nix
/// only knows where an attribute starts, so the file is parsed to find where its parts end.
/// `value` is the path from the attribute to the wrong value, through lists and sets written
/// there, since nix places neither a list's items nor a value. `name` is the attribute's own name.
/// An inherited attribute has no value of its own and its name is taken.
fn span(
    trees: &mut std::collections::HashMap<String, rnix::SyntaxNode>,
    file: &str,
    source: &str,
    start: usize,
    value: Option<&[String]>,
    name: Option<&str>,
) -> std::ops::Range<usize> {
    use rnix::ast::AttrpathValue;
    use rowan::ast::AstNode;

    let root = trees
        .entry(file.to_owned())
        .or_insert_with(|| rnix::Root::parse(source).syntax());
    let Ok(offset) = u32::try_from(start) else {
        return start..start + 1;
    };

    let offset = rnix::TextSize::from(offset);
    let attribute = root
        .descendants()
        .filter_map(AttrpathValue::cast)
        .find(|attribute| attribute.syntax().text_range().start() == offset);
    let range = match attribute {
        Some(attribute) => {
            let path = attribute.attrpath();
            let attrs: Vec<_> = path.iter().flat_map(|path| path.attrs()).collect();
            let named = |attr: &rnix::ast::Attr| {
                name.is_some_and(|name| attr.syntax().text().to_string().trim_matches('"') == name)
            };
            // A dotted name such as `on.push = {};` is placed at its first part, and the value
            // written belongs to its last part only.
            let own = name.is_none() || attrs.last().is_some_and(named);
            let found = value
                .filter(|_| own)
                .zip(attribute.value())
                .map(|(below, written)| within(written.syntax().clone(), below));

            found.map(|node| node.text_range()).or_else(|| {
                attrs
                    .iter()
                    .rfind(|attr| named(attr))
                    .map(|attr| attr.syntax().text_range())
                    .or_else(|| path.map(|path| path.syntax().text_range()))
            })
        }
        None => root
            .token_at_offset(offset)
            .right_biased()
            .map(|token| token.text_range()),
    };

    range.map_or(start..start + 1, |range| {
        usize::from(range.start())..usize::from(range.end())
    })
}

/// The part of a written value that a path names, through the items of lists and the fields of
/// sets as they are written. A value computed in nix has no parts to look into, so the deepest
/// part found is taken.
fn within(node: rnix::SyntaxNode, path: &[String]) -> rnix::SyntaxNode {
    use rnix::ast::{AttrSet, HasEntry, List, Paren};
    use rowan::ast::AstNode;

    let Some((first, rest)) = path.split_first() else {
        return node;
    };

    let next = if let Some(paren) = Paren::cast(node.clone()) {
        return paren
            .expr()
            .map_or(node, |expr| within(expr.syntax().clone(), path));
    } else if let Some(list) = List::cast(node.clone()) {
        first
            .parse()
            .ok()
            .and_then(|index| list.items().nth(index))
            .map(|item| item.syntax().clone())
    } else if let Some(set) = AttrSet::cast(node.clone()) {
        set.attrpath_values()
            .find(|entry| {
                entry.attrpath().is_some_and(|path| {
                    let attrs: Vec<String> = path
                        .attrs()
                        .map(|attr| {
                            attr.syntax()
                                .text()
                                .to_string()
                                .trim_matches('"')
                                .to_owned()
                        })
                        .collect();
                    attrs == [first.clone()]
                })
            })
            .and_then(|entry| entry.value())
            .map(|value| value.syntax().clone())
    } else {
        None
    };

    next.map_or(node, |next| within(next, rest))
}

/// The places a wrong value is used at that an error shows.
const SHOWN_USES: usize = 2;

/// Problems with one message at one place, with the line of the rules it is on, from the files
/// nix wrote into the rules, and each place around it in another file.
pub(crate) fn report(group: &[&brawl_rules::Problem], rules: &serde_json::Value) -> String {
    use annotate_snippets::renderer::DecorStyle;
    use annotate_snippets::{AnnotationKind, Element, Level, Renderer, Snippet};
    use std::io::IsTerminal;

    let first = group[0];
    let mut seen = std::collections::BTreeSet::new();
    let mut placed: Vec<(bool, brawl_rules::Placed)> = group
        .iter()
        .flat_map(|problem| problem.places(rules).into_iter().enumerate())
        .filter(|(_, placed)| {
            let place = &placed.place;
            seen.insert((place.file.clone(), place.line, place.column))
        })
        .map(|(index, placed)| (index == 0, placed))
        .collect();

    // The places an attribute is used at come before the step, job or project that holds them.
    placed.sort_by_key(|(primary, placed)| (!primary, std::cmp::Reverse(placed.names.len())));
    // A value used in many places would bury the error, so only the first few are shown.
    let mut uses = 0;
    placed.retain(|(primary, placed)| {
        if *primary || placed.inside().is_some() {
            return true;
        }

        uses += 1;

        uses <= SHOWN_USES
    });
    let hidden = uses.saturating_sub(SHOWN_USES);
    let mut trees = std::collections::HashMap::new();
    let snippets: Vec<_> = placed
        .iter()
        .filter_map(|(primary, placed)| {
            let place = &placed.place;
            let source = rules["files"][&place.file].as_str()?;
            let start = source
                .split_inclusive('\n')
                .take(place.line.checked_sub(1)?)
                .map(str::len)
                .sum::<usize>()
                + place.column.checked_sub(1)?;
            // The wrong value is underlined where it is written, and the name otherwise.
            let names = first.names();
            let below = names.get(placed.names.len()..).unwrap_or_default();
            let value = (*primary && first.value).then_some(below);
            let name = primary.then(|| placed.names.last()).flatten();
            let span = span(
                &mut trees,
                &place.file,
                source,
                start,
                value,
                name.map(String::as_str),
            );
            // The suggestion goes under the name it is for, so it is read with the problem.
            let annotation = if *primary {
                let annotation = AnnotationKind::Primary.span(span);
                match &first.help {
                    Some(help) => annotation.label(help),
                    None => annotation,
                }
            } else {
                AnnotationKind::Context.span(span).label(placed.role())
            };

            Some((
                placed.inside().is_some(),
                Snippet::source(source)
                    .path(&place.file)
                    .annotation(annotation),
            ))
        })
        .collect();
    if snippets.is_empty() {
        return format!("error: {}", first.show(rules));
    }

    let more = match hidden {
        0 => None,
        1 => Some("used in 1 additional location".to_owned()),
        count => Some(format!("used in {count} additional locations")),
    };
    let title = first.short();
    // The count of the uses left out follows the uses shown, before the parts around them.
    let mut elements: Vec<Element> = Vec::new();
    let mut counted = false;
    for (inside, snippet) in snippets {
        if inside && !counted {
            counted = true;
            elements.extend(more.as_deref().map(|more| Level::NOTE.message(more).into()));
        }

        elements.push(snippet.into());
    }

    if !counted {
        elements.extend(more.as_deref().map(|more| Level::NOTE.message(more).into()));
    }

    let mut group_element = Level::ERROR.primary_title(&title).elements(elements);
    let contexts: std::collections::BTreeSet<String> = group
        .iter()
        .filter_map(|problem| problem.context())
        .collect();
    for context in contexts {
        group_element = group_element.element(Level::NOTE.message(context));
    }

    let renderer = if std::io::stderr().is_terminal() {
        Renderer::styled()
    } else {
        Renderer::plain()
    }
    .decor_style(DecorStyle::Unicode);

    renderer.render(&[group_element]).to_string()
}

#[cfg(test)]
mod tests {

    #[test]
    fn underlines_the_value_or_the_name() {
        let source = "{ a = \"x\"; inherit b; c.d = 1; e = [1 { f = 2; }]; }";
        let mut trees = std::collections::HashMap::new();
        let mut text = |start: usize, value: Option<&[&str]>, name: Option<&str>| {
            let below: Option<Vec<String>> =
                value.map(|path| path.iter().map(|&name| name.to_owned()).collect());
            let range = super::span(&mut trees, "f.nix", source, start, below.as_deref(), name);

            source[range].to_owned()
        };

        assert_eq!(text(2, Some(&[]), None), "\"x\"");
        assert_eq!(text(2, None, None), "a");
        assert_eq!(text(19, Some(&[]), None), "b");
        assert_eq!(text(22, None, None), "c.d");
        assert_eq!(text(22, Some(&[]), None), "1");
        assert_eq!(text(22, None, Some("d")), "d");
        // The value of `c.d` is not the value of `c`, so `c` is underlined by its name.
        assert_eq!(text(22, Some(&[]), Some("c")), "c");
        assert_eq!(text(22, Some(&[]), Some("d")), "1");
        // Nix places no item of a list, and the item is found in the list as written.
        assert_eq!(text(31, Some(&["1", "f"]), Some("e")), "2");
        assert_eq!(text(31, Some(&["5"]), Some("e")), "[1 { f = 2; }]");
    }
}
