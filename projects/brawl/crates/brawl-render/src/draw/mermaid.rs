use std::fmt::Write;

use super::{Arrow, Renderer, Shape};

/// A mermaid flowchart.
pub struct Mermaid;

fn text(text: &str) -> String {
    text.replace('"', "#quot;")
}

impl Renderer for Mermaid {
    fn start(&self) -> &'static str {
        "flowchart LR\n"
    }

    fn open(&self, out: &mut String, id: &str, label: &str, indent: &str) {
        let _ = writeln!(out, "{indent}subgraph {id}[\"{}\"]", text(label));
    }

    fn close(&self, out: &mut String, indent: &str) {
        let _ = writeln!(out, "{indent}end");
    }

    fn node(&self, out: &mut String, id: &str, label: &str, shape: &Shape, indent: &str) {
        let (open, close) = match shape {
            Shape::Start => ("([", "])"),
            Shape::Process => ("[", "]"),
            Shape::Subroutine => ("[[", "]]"),
            Shape::Stored => ("[(", ")]"),
            Shape::Decision => ("{", "}"),
            Shape::Loop => ("{{", "}}"),
            Shape::Data => ("[/", "/]"),
        };
        let _ = writeln!(out, "{indent}{id}{open}\"{}\"{close}", text(label));
    }

    fn arrow(&self, out: &mut String, from: &str, to: &str, arrow: &Arrow, indent: &str) {
        let _ = match arrow {
            Arrow::Runs => writeln!(out, "{indent}{from} --> {to}"),
            Arrow::Secret => writeln!(out, "{indent}{from} -.-> {to}"),
            Arrow::Output(field) => {
                writeln!(out, "{indent}{from} -. \"{}\" .-> {to}", text(field))
            }
        };
    }
}
