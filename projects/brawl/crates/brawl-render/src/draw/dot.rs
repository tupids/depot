use std::fmt::Write;

use super::{Arrow, Renderer, Shape};

/// The dot language of Graphviz.
pub struct Dot;

fn text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

impl Renderer for Dot {
    fn start(&self) -> &'static str {
        "digraph brawl {\n  rankdir=LR;\n"
    }

    fn end(&self) -> &'static str {
        "}\n"
    }

    fn open(&self, out: &mut String, id: &str, label: &str, indent: &str) {
        let _ = writeln!(
            out,
            "{indent}subgraph cluster_{id} {{\n{indent}  label=\"{}\";",
            text(label)
        );
    }

    fn close(&self, out: &mut String, indent: &str) {
        let _ = writeln!(out, "{indent}}}");
    }

    fn node(&self, out: &mut String, id: &str, label: &str, shape: &Shape, indent: &str) {
        let shape = match shape {
            Shape::Start => "oval",
            Shape::Process => "box",
            Shape::Subroutine => "box, peripheries=2",
            Shape::Stored => "cylinder",
            Shape::Decision => "diamond",
            Shape::Loop => "hexagon",
            Shape::Data => "parallelogram",
        };
        let _ = writeln!(
            out,
            "{indent}{id} [label=\"{}\", shape={shape}];",
            text(label)
        );
    }

    fn arrow(&self, out: &mut String, from: &str, to: &str, arrow: &Arrow, indent: &str) {
        let _ = match arrow {
            Arrow::Runs => writeln!(out, "{indent}{from} -> {to};"),
            Arrow::Secret => writeln!(out, "{indent}{from} -> {to} [style=dashed];"),
            Arrow::Output(field) => writeln!(
                out,
                "{indent}{from} -> {to} [style=dashed, label=\"{}\"];",
                text(field)
            ),
        };
    }
}
