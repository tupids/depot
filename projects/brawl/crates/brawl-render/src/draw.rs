//! The step graph drawn as a mermaid, dot or d2 flowchart.

use std::collections::{BTreeMap, BTreeSet};

use brawl_rules::graph::*;

use crate::vault_label;

mod d2;
mod dot;
mod mermaid;

pub use self::d2::D2;
pub use self::dot::Dot;
pub use self::mermaid::Mermaid;

/// An arrow of a drawing, from the id of a part to the id of one that reads it.
pub enum Arrow {
    /// The trigger starts a step, or a step is needed by another.
    Runs,
    /// A secret is handed to a step.
    Secret,
    /// A step reads this secret output of another.
    Output(String),
}

/// The shape of a node, after the symbols of a flowchart (ISO 5807).
#[derive(Clone, Copy)]
pub enum Shape {
    /// What starts the job: a terminal.
    Start,
    /// A plain step: a process.
    Process,
    /// Commands run on one machine: a predefined process.
    Subroutine,
    /// A resource, which keeps state between runs: stored data.
    Stored,
    /// A gate the job waits on, such as an approval: a decision.
    Decision,
    /// A step for each item, or one that follows another: a loop.
    Loop,
    /// A secret handed to a step: data.
    Data,
}

impl Shape {
    fn of(kind: &str) -> Shape {
        match kind {
            "together" => Shape::Subroutine,
            "resource" => Shape::Stored,
            "approval" | "changed" => Shape::Decision,
            "each" | "follow" => Shape::Loop,
            _ => Shape::Process,
        }
    }
}

/// A job of a drawing: its trigger, its steps and the secrets they are given, each by its id,
/// the text shown for it and its shape, and the arrows between them.
struct DrawnJob {
    name: String,
    nodes: Vec<(String, String, Shape)>,
    arrows: Vec<(String, String, Arrow)>,
}

/// Each project with a job, and its jobs, which mermaid and dot each write their own way. A
/// secret is drawn in each job that uses it, so its arrows stay inside the job.
fn drawing(graph: &Graph) -> Vec<(String, Vec<DrawnJob>)> {
    let mut count = 0;
    let mut id = |prefix: &str| {
        count += 1;

        format!("{prefix}{count}")
    };
    let mut projects = Vec::new();
    for (name, project) in &graph.projects {
        let mut jobs = Vec::new();
        for (job_name, job) in &project.jobs {
            let trigger_id = id("t");
            let triggers: Vec<&str> = job
                .on
                .as_object()
                .map(|on| on.keys().map(String::as_str).collect())
                .unwrap_or_default();
            let ids: BTreeMap<&String, String> =
                job.steps.keys().map(|step| (step, id("n"))).collect();
            let mut secrets: BTreeMap<VaultKey, String> = BTreeMap::new();
            let mut drawn = DrawnJob {
                name: job_name.clone(),
                nodes: vec![(
                    trigger_id.clone(),
                    format!("{} · trigger", triggers.join(", ")),
                    Shape::Start,
                )],
                arrows: Vec::new(),
            };
            for (step_name, node) in &job.steps {
                let to = &ids[step_name];
                let shown = format!("{step_name} · {}", node.kind);
                drawn.nodes.push((to.clone(), shown, Shape::of(&node.kind)));
                if node.needs.is_empty() {
                    drawn
                        .arrows
                        .push((trigger_id.clone(), to.clone(), Arrow::Runs));
                }

                for needed in &node.needs {
                    if let Some(from) = ids.get(needed) {
                        drawn.arrows.push((from.clone(), to.clone(), Arrow::Runs));
                    }
                }

                let mut seen = BTreeSet::new();
                for usage in &node.usages {
                    let arrow = match &usage.source {
                        UsageSource::Vault { vault, key, .. } => {
                            let from = secrets
                                .entry(VaultKey::new(vault, key))
                                .or_insert_with(|| {
                                    let from = id("s");
                                    let text = format!("secret · {}", vault_label(vault, key));
                                    drawn.nodes.push((from.clone(), text, Shape::Data));

                                    from
                                })
                                .clone();

                            (from, Arrow::Secret)
                        }
                        UsageSource::Output { step, field, .. } => match ids.get(step) {
                            Some(from) => {
                                (from.clone(), Arrow::Output(format!("secretOut.{field}")))
                            }
                            None => continue,
                        },
                    };
                    let label = match &arrow.1 {
                        Arrow::Output(field) => field.clone(),
                        _ => String::new(),
                    };
                    if seen.insert((arrow.0.clone(), label)) {
                        drawn.arrows.push((arrow.0, to.clone(), arrow.1));
                    }
                }
            }

            jobs.push(drawn);
        }

        if !jobs.is_empty() {
            projects.push((name.clone(), jobs));
        }
    }

    projects
}

/// A language a drawing is written in. Each project and each job of it is a group, holding the
/// job's nodes and arrows.
pub trait Renderer {
    /// The text before the first group.
    fn start(&self) -> &'static str;

    /// The text after the last group.
    fn end(&self) -> &'static str {
        ""
    }

    /// How many levels in the outermost groups are, since some languages wrap the drawing in one.
    fn depth(&self) -> usize {
        1
    }

    fn open(&self, out: &mut String, id: &str, label: &str, indent: &str);

    fn close(&self, out: &mut String, indent: &str);

    fn node(&self, out: &mut String, id: &str, text: &str, shape: &Shape, indent: &str);

    fn arrow(&self, out: &mut String, from: &str, to: &str, arrow: &Arrow, indent: &str);
}

/// The graph drawn in the language of `renderer`.
pub fn render(graph: &Graph, renderer: &impl Renderer) -> String {
    let pad = |depth: usize| "  ".repeat(renderer.depth() + depth);
    let mut out = renderer.start().to_owned();
    for (index, (name, jobs)) in drawing(graph).iter().enumerate() {
        renderer.open(&mut out, &format!("p{index}"), name, &pad(0));
        for (job_index, job) in jobs.iter().enumerate() {
            renderer.open(
                &mut out,
                &format!("p{index}j{job_index}"),
                &job.name,
                &pad(1),
            );
            for (id, text, shape) in &job.nodes {
                renderer.node(&mut out, id, text, shape, &pad(2));
            }

            for (from, to, arrow) in &job.arrows {
                renderer.arrow(&mut out, from, to, arrow, &pad(2));
            }

            renderer.close(&mut out, &pad(1));
        }

        renderer.close(&mut out, &pad(0));
    }

    out.push_str(renderer.end());

    out
}
