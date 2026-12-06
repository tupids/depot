use std::collections::{HashMap, VecDeque};

use super::line::{Level, Line, device_line, emulator_line};

/// The number of lines of a log the page keeps and asks the device for at
/// the start.
pub(super) const KEPT: usize = 20_000;

/// The most new lines held back while paused, on top of the lines being read.
/// Past it the oldest held lines go, which leaves a gap, since the device
/// keeps logging for as long as the pause lasts.
const HELD: usize = 10_000;

pub(super) struct Filters<'a> {
    /// Text a line must contain, in lower case.
    pub(super) text: String,
    pub(super) least: Level,
    pub(super) app: Option<String>,
    pub(super) names: &'a HashMap<u32, String>,
}

impl Filters<'_> {
    pub(super) fn pass(&self, line: &Line, emulator: bool) -> bool {
        let has = |part: &str| part.to_lowercase().contains(&self.text);

        self.keeps(line, emulator)
            && self.of_app(line, emulator) == Some(true)
            && (self.text.is_empty() || has(line.message) || line.tag.is_some_and(has))
    }

    /// The level and app filters, without the search text. A line they leave
    /// out is not kept, so a busy device does not push the lines being read
    /// out of `KEPT`. A line from a process not known yet is kept, since the
    /// processes are listed every few seconds (device_log.rs) and a new app's
    /// first lines come before that.
    fn keeps(&self, line: &Line, emulator: bool) -> bool {
        // A line without a level is a note from logcat itself.
        let grave = line
            .level
            .map_or(self.least == Level::Verbose, |level| level >= self.least);

        grave && self.of_app(line, emulator) != Some(false)
    }

    /// None for a line whose process is not known yet. An emulator's own
    /// output belongs to no app, so the app filter is ignored for it.
    fn of_app(&self, line: &Line, emulator: bool) -> Option<bool> {
        let Some(app) = self.app.as_deref().filter(|_| !emulator) else {
            return Some(true);
        };
        let name = self.names.get(&line.pid?)?;

        // An app's processes are named after its package, optionally
        // followed by a colon and a suffix.
        Some(
            name.strip_prefix(app)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(':')),
        )
    }
}

#[derive(Default)]
pub(super) struct Log {
    /// True for an emulator's own output, whose lines have another form.
    pub(super) emulator: bool,
    /// The kept lines with their numbers, oldest first. A line is numbered
    /// from the first that ever came, so its number stays as others go.
    pub(super) lines: VecDeque<(u64, String)>,
    /// The number the next line gets.
    next: u64,
    /// The numbers of the lines that pass the filters, in order.
    pub(super) shown: VecDeque<u64>,
    /// Bumped whenever `shown` is rebuilt, so the layout in frame.rs knows
    /// to start over.
    pub(super) sifted: u32,
    /// The number of the first line held back by a pause.
    held_from: Option<u64>,
}

impl Log {
    pub(super) fn emulator() -> Self {
        Self {
            emulator: true,
            ..Self::default()
        }
    }

    pub(super) fn parse<'a>(&self, raw: &'a str) -> Line<'a> {
        if self.emulator {
            emulator_line(raw)
        } else {
            device_line(raw)
        }
    }

    pub(super) fn line(&self, number: u64) -> Option<&str> {
        let at = self
            .lines
            .binary_search_by_key(&number, |(number, _)| *number)
            .ok()?;

        Some(&self.lines[at].1)
    }

    pub(super) fn clear(&mut self) {
        self.lines.clear();
        self.shown.clear();
        self.held_from = None;
        self.sifted = self.sifted.wrapping_add(1);
    }

    /// The index in `lines` of the first held line, or their end.
    fn held_at(&self) -> usize {
        self.held_from.map_or(self.lines.len(), |from| {
            self.lines.partition_point(|(number, _)| *number < from)
        })
    }

    /// The lines held back by the pause.
    pub(super) fn held(&self) -> usize {
        self.lines.len() - self.held_at()
    }

    pub(super) fn filter(&mut self, filters: &Filters) {
        let passing = self
            .lines
            .iter()
            .filter(|(_, raw)| filters.pass(&self.parse(raw), self.emulator))
            .map(|(number, _)| *number)
            .collect();

        self.shown = passing;
        self.sifted = self.sifted.wrapping_add(1);
    }

    /// Adds the new lines the filters keep, or all of an emulator's output.
    /// While `held`, they are kept but not shown, which is how a paused log
    /// stays still, and no line being read is dropped.
    pub(super) fn push(&mut self, new: &str, filters: &Filters, held: bool) {
        if held {
            self.held_from.get_or_insert(self.next);
        } else {
            self.held_from = None;
        }

        for raw in new.lines() {
            let line = self.parse(raw);

            // An emulator's output is fetched whole each time, and
            // output_log.rs compares it with what is kept.
            if !self.emulator && !filters.keeps(&line, false) {
                continue;
            }

            if !held && filters.pass(&line, self.emulator) {
                self.shown.push_back(self.next);
            }

            self.lines.push_back((self.next, raw.to_owned()));
            self.next += 1;
        }

        if held {
            let at = self.held_at();
            let excess = self.held().saturating_sub(HELD);

            self.lines.drain(at..at + excess);
        } else {
            self.trim();
        }
    }

    /// Drops the lines past `KEPT`. The oldest of those the search hides go
    /// first, so the lines found stay until they alone fill the log.
    fn trim(&mut self) {
        let excess = self.lines.len().saturating_sub(KEPT);

        if excess == 0 {
            return;
        }

        let hidden = self.lines.len() - self.shown.len();
        let mut hidden_gone = excess.min(hidden);
        let mut shown_gone = excess - hidden_gone;
        let shown_dropped = shown_gone;
        let mut shown = self.shown.iter().peekable();

        self.lines.retain(|(number, _)| {
            let is_shown = shown.next_if_eq(&number).is_some();
            let goes = if is_shown {
                &mut shown_gone
            } else {
                &mut hidden_gone
            };

            if *goes == 0 {
                return true;
            }

            *goes -= 1;

            false
        });
        self.shown.drain(..shown_dropped);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_the_filters_leave_out_are_not_kept() {
        let names = HashMap::from([(1, "com.example".to_owned()), (2, "other".to_owned())]);
        let filters = Filters {
            text: "two".to_owned(),
            least: Level::Info,
            app: Some("com.example".to_owned()),
            names: &names,
        };
        let mut log = Log::default();

        log.push(
            "11-20 01:47:12.345 I/Ex(    1): one\n\
             11-20 01:47:12.345 I/Ex(    1): two\n\
             11-20 01:47:12.345 D/Ex(    1): two\n\
             11-20 01:47:12.345 I/Other(    2): two\n",
            &filters,
            false,
        );

        // The search text only hides a line, so `one` is kept.
        assert_eq!(log.lines.len(), 2);
        assert_eq!(log.shown, [1]);
    }

    #[test]
    fn a_line_from_a_process_not_known_yet_is_kept_hidden() {
        let mut names = HashMap::new();
        let mut log = Log::default();
        let line = "11-20 01:47:12.345 I/Ex(    3): started\n";

        log.push(
            line,
            &Filters {
                text: String::new(),
                least: Level::Verbose,
                app: Some("com.example".to_owned()),
                names: &names,
            },
            false,
        );

        assert_eq!(log.lines.len(), 1);
        assert!(log.shown.is_empty());

        names.insert(3, "com.example".to_owned());
        log.filter(&Filters {
            text: String::new(),
            least: Level::Verbose,
            app: Some("com.example".to_owned()),
            names: &names,
        });

        assert_eq!(log.shown, [0]);
    }

    #[test]
    fn a_pause_keeps_the_lines_being_read() {
        let names = HashMap::new();
        let filters = Filters {
            text: String::new(),
            least: Level::Verbose,
            app: None,
            names: &names,
        };
        let mut log = Log::default();
        let many = |from: usize, count: usize| {
            (from..from + count)
                .map(|at| format!("{at}\n"))
                .collect::<String>()
        };

        log.push(&many(0, KEPT), &filters, false);
        log.push(&many(KEPT, HELD + 5), &filters, true);

        assert_eq!(log.line(0), Some("0"));
        assert_eq!(log.held(), HELD);
        assert_eq!(log.line(KEPT as u64), None);
        assert_eq!(
            log.line((KEPT + 5) as u64),
            Some(format!("{}", KEPT + 5).as_str())
        );

        log.push(&many(KEPT + HELD + 5, 1), &filters, false);

        assert_eq!(log.lines.len(), KEPT);
    }

    #[test]
    fn the_lines_found_outlast_the_hidden_ones() {
        let names = HashMap::new();
        let filters = Filters {
            text: "found".to_owned(),
            least: Level::Verbose,
            app: None,
            names: &names,
        };
        let mut log = Log::default();

        log.push("found\n", &filters, false);
        log.push(&"other\n".repeat(KEPT), &filters, false);

        assert_eq!(log.lines.len(), KEPT);
        assert_eq!(log.line(0), Some("found"));
        assert_eq!(log.shown, [0]);
        assert_eq!(log.line(1), None);
    }
}
