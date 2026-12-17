use std::fmt::Write;

use super::{Arrow, Renderer, Shape};

/// The D2 language, <https://d2lang.com>.
pub struct D2;

const DASHED: &str = "{ style.stroke-dash: 3 }";

fn text(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Renderer for D2 {
    fn start(&self) -> &'static str {
        "direction: right\n"
    }

    // D2 has no block around the drawing, so projects are not indented.
    fn depth(&self) -> usize {
        0
    }

    fn open(&self, out: &mut String, _id: &str, label: &str, indent: &str) {
        let _ = writeln!(out, "{indent}{}: {{", text(label));
    }

    fn close(&self, out: &mut String, indent: &str) {
        let _ = writeln!(out, "{indent}}}");
    }

    fn node(&self, out: &mut String, id: &str, label: &str, shape: &Shape, indent: &str) {
        let style = match shape {
            Shape::Start => " { shape: oval }",
            Shape::Process => "",
            Shape::Subroutine => " { style.double-border: true }",
            Shape::Stored => " { shape: cylinder }",
            Shape::Decision => " { shape: diamond }",
            Shape::Loop => " { shape: hexagon }",
            Shape::Data => " { shape: parallelogram }",
        };
        let _ = writeln!(out, "{indent}{id}: {}{style}", text(label));
    }

    fn arrow(&self, out: &mut String, from: &str, to: &str, arrow: &Arrow, indent: &str) {
        let _ = match arrow {
            Arrow::Runs => writeln!(out, "{indent}{from} -> {to}"),
            Arrow::Secret => writeln!(out, "{indent}{from} -> {to}: {DASHED}"),
            Arrow::Output(field) => {
                writeln!(out, "{indent}{from} -> {to}: {} {DASHED}", text(field))
            }
        };
    }
}
