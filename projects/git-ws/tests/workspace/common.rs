//! A small monorepo with a bare origin, and the git commands that the tests run on it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const WORKSPACE_B: &str = r#"[mappings]
".modules/a" = "projects/a"
".workspace" = ".workspace"
".workspace/docs" = "docs"
"flake.nix" = "flake.nix"
"flake.lock" = "flake.lock"
"#;

pub const WORKSPACE_C: &str = "[mappings]\n\".modules/a\" = \"projects/a\"\n";

/// The fields of a record of `git ws op log --porcelain`, after the number of the entry.
pub const VIEW: usize = 1;
pub const LOCATION: usize = 2;
pub const REV: usize = 3;
pub const HEAD: usize = 4;
pub const TIME: usize = 5;
pub const ACTION: usize = 6;

const FILES: &[(&str, &str)] = &[
    ("README.md", "root\n"),
    ("flake.nix", "{}\n"),
    ("flake.lock", "{}\n"),
    (".workspace/README.md", "ws\n"),
    ("docs/README.md", "docs\n"),
    ("projects/a/lib.txt", "a\n"),
    ("projects/b/main.txt", "b\n"),
    ("projects/b/.workspace.toml", WORKSPACE_B),
    ("projects/c/secret.txt", "c\n"),
    (
        "projects/d/.workspace.toml",
        "[mappings]\n\"x\" = \"nope\"\n",
    ),
];

fn write_file(root: &Path, name: &str, text: &str) {
    let path = root.join(name);

    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

pub struct Test {
    tmp: tempfile::TempDir,

    /// The bare monorepo.
    pub origin: PathBuf,

    /// A plain clone of the monorepo, for the commits of other people.
    pub src: PathBuf,

    /// The workspace.
    pub workspace: PathBuf,

    /// The monorepo, as `git ws clone` is given it.
    pub url: String,

    /// Extra environment for every git command.
    pub env: Vec<(&'static str, String)>,
}

impl Test {
    /// A monorepo with the projects a, b, c and d, and no workspace yet.
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let test = Self {
            tmp,
            origin: root.join("origin.git"),
            src: root.join("src"),
            workspace: root.join("workspace"),
            url: root.join("origin.git").display().to_string(),
            env: Vec::new(),
        };

        std::fs::create_dir(&test.src).unwrap();
        test.src("init -q -b main");

        for (name, text) in FILES {
            write_file(&test.src, name, text);
        }

        test.src("add -A");
        test.src("commit -q -m init");
        test.src(&format!("clone -q --bare . {}", test.url));
        test.src(&format!("remote add origin {}", test.url));

        test
    }

    /// A monorepo with a workspace of one of its projects.
    pub fn workspace(project: &str) -> Self {
        let test = Self::new();

        test.clone(&format!("projects/{project}"));

        test
    }

    /// A monorepo where projects/c has a .workspace.toml too, with a workspace of projects/b.
    pub fn two_workspaces() -> Self {
        let test = Self::new();

        test.upstream("projects/c/.workspace.toml", WORKSPACE_C);
        test.clone("projects/b");

        test
    }

    pub fn tmp(&self) -> PathBuf {
        self.tmp.path().canonicalize().unwrap()
    }

    /// A clone of a path links every object of the monorepo, also those of other branches. A
    /// URL only brings the branch that is asked for, as a real host does.
    pub fn over_transport(&mut self) {
        self.url = format!("file://{}", self.origin.display());
    }

    /// A git command in `dir`. Git finds `git ws` as the file git-ws on the PATH, which
    /// is the program that cargo built for this test run.
    pub fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let built = Path::new(env!("CARGO_BIN_EXE_git-ws")).parent().unwrap();
        let old = std::env::var_os("PATH").unwrap_or_default();
        let folders = std::iter::once(built.to_path_buf()).chain(std::env::split_paths(&old));
        let mut command = Command::new("git");

        // The user's own git config is kept out, so signing or hooks cannot change the result.
        command
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("PATH", std::env::join_paths(folders).unwrap())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null());

        command
    }

    /// Runs a command that has to end as `succeeds` says. Returns what it printed, and what
    /// it printed as errors.
    pub fn run(&self, mut command: Command, succeeds: bool) -> (String, String) {
        let output = command.output().unwrap();
        let printed = String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_string();
        let errors = String::from_utf8_lossy(&output.stderr)
            .trim_end()
            .to_string();

        assert_eq!(
            output.status.success(),
            succeeds,
            "{command:?}\n{printed}{errors}"
        );

        (printed, errors)
    }

    /// Runs git in `dir`. The words of `args` are split at spaces.
    fn git_in(&self, dir: &Path, args: &str) -> String {
        let words: Vec<&str> = args.split_whitespace().collect();

        self.run(self.command(dir, &words), true).0
    }

    /// Runs git in the workspace.
    pub fn git(&self, args: &str) -> String {
        self.git_in(&self.workspace, args)
    }

    /// Runs git in the bare monorepo.
    pub fn mono(&self, args: &str) -> String {
        self.git_in(&self.origin, args)
    }

    /// Runs git in the other clone of the monorepo.
    pub fn src(&self, args: &str) -> String {
        self.git_in(&self.src, args)
    }

    /// The lines that git prints in the workspace.
    pub fn lines(&self, args: &str) -> Vec<String> {
        self.git(args).lines().map(str::to_string).collect()
    }

    /// One field of each entry of `git ws op log --porcelain`, the newest first.
    pub fn oplog(&self, field: usize) -> Vec<String> {
        let field = |record: String| record.split('\t').nth(field).unwrap().to_string();

        self.lines("ws op log --porcelain")
            .into_iter()
            .map(field)
            .collect()
    }

    /// The errors of a git command in the workspace that has to fail.
    pub fn fails(&self, args: &str) -> String {
        let words: Vec<&str> = args.split_whitespace().collect();

        self.run(self.command(&self.workspace, &words), false).1
    }

    /// The messages of a git command in the workspace that succeeds.
    pub fn says(&self, args: &str) -> String {
        let words: Vec<&str> = args.split_whitespace().collect();

        self.run(self.command(&self.workspace, &words), true).1
    }

    /// What a git command in the workspace prints at a terminal where `answer` is typed. The
    /// terminal is made by `script` of util-linux. None if that is not installed.
    pub fn at_terminal(&self, args: &str, answer: &str) -> Option<String> {
        let words: Vec<&str> = args.split_whitespace().collect();
        let git = self.command(&self.workspace, &words);
        let line: Vec<_> = std::iter::once(git.get_program())
            .chain(git.get_args())
            .map(|word| word.to_string_lossy())
            .collect();
        let mut script = Command::new("script");

        script
            .args(["-qec", &line.join(" "), "/dev/null"])
            .envs(
                git.get_envs()
                    .filter_map(|(name, value)| Some((name, value?))),
            )
            // Colors are judged by these two, and the sandbox of a build sets neither.
            .env("TERM", "xterm")
            .env_remove("NO_COLOR")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let Ok(mut child) = script.spawn() else {
            eprintln!("skipped, because script is not installed");

            return None;
        };

        child
            .stdin
            .take()
            .unwrap()
            .write_all(answer.as_bytes())
            .unwrap();

        let output = child.wait_with_output().unwrap();

        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// `git ws clone` of the project that `options` starts with. The rest are its options.
    fn clone_command(&self, options: &str) -> Command {
        let mut options = options.split_whitespace();
        let source = format!("{}:{}", self.url, options.next().unwrap());
        let mut words = vec!["ws", "clone"];

        words.extend(options);
        words.extend([source.as_str(), self.workspace.to_str().unwrap()]);

        self.command(&self.tmp(), &words)
    }

    /// Makes the workspace with `git ws clone`.
    pub fn clone(&self, options: &str) {
        self.run(self.clone_command(options), true);
    }

    pub fn clone_fails(&self, options: &str) -> String {
        self.run(self.clone_command(options), false).1
    }

    /// Writes a file in the workspace.
    pub fn write(&self, name: &str, text: &str) {
        write_file(&self.workspace, name, text);
    }

    /// Commits everything that changed in the workspace with its hooks off. The commit then stays
    /// in the layout of the view, as one does that was made with `core.hooksPath` set.
    pub fn commit_in_view(&self, subject: &str) {
        self.git("add -A");
        self.run(
            self.command(
                &self.workspace,
                &[
                    "-c",
                    "core.hooksPath=/dev/null",
                    "commit",
                    "-q",
                    "-m",
                    subject,
                ],
            ),
            true,
        );
    }

    /// Commits everything that changed in the workspace.
    pub fn commit(&self, subject: &str) {
        self.git("add -A");
        self.run(
            self.command(&self.workspace, &["commit", "-q", "-m", subject]),
            true,
        );
    }

    /// Writes a file in the other clone of the monorepo.
    pub fn src_write(&self, name: &str, text: &str) {
        write_file(&self.src, name, text);
    }

    /// Runs git in the other clone of the monorepo, with the date for the commit it makes.
    pub fn src_at(&self, date: &str, args: &[&str]) {
        let mut command = self.command(&self.src, args);

        command.env("GIT_COMMITTER_DATE", date);
        self.run(command, true);
    }

    /// A commit with the subject "upstream" that someone else pushed to the monorepo.
    pub fn upstream(&self, name: &str, text: &str) {
        self.upstream_files(&[(name, text)]);
    }

    /// The same for several files.
    pub fn upstream_files(&self, files: &[(&str, &str)]) {
        self.src("pull -q origin main");

        for (name, text) in files {
            self.src_write(name, text);
        }

        self.src("add -A");
        self.src("commit -q -m upstream");
        self.src("push -q origin main");
    }

    /// The same with the date of the commit.
    pub fn upstream_at(&self, date: &str, files: &[(&str, &str)]) {
        self.src("pull -q origin main");

        for (name, text) in files {
            self.src_write(name, text);
        }

        self.src("add -A");
        self.src_at(date, &["commit", "-q", "-m", "upstream"]);
        self.src("push -q origin main");
    }

    /// The content of a file in the workspace.
    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.workspace.join(name)).unwrap()
    }

    pub fn exists(&self, name: &str) -> bool {
        self.workspace.join(name).exists()
    }

    /// The commit that is checked out in the workspace.
    pub fn head(&self) -> String {
        self.git("rev-parse HEAD")
    }

    /// A commit of the monorepo.
    pub fn tip(&self, revision: &str) -> String {
        self.mono(&format!("rev-parse {revision}"))
    }

    /// The content of a file on the main branch of the monorepo, without the newline at its
    /// end.
    pub fn pushed(&self, name: &str) -> String {
        self.mono(&format!("show main:{name}"))
    }

    /// The files that the newest commit on the main branch of the monorepo changed.
    pub fn changed(&self) -> Vec<String> {
        let names = self.mono("diff --name-only main~1 main");

        names.lines().map(str::to_string).collect()
    }

    /// The subjects of the newest commits in the workspace.
    pub fn subjects(&self, count: usize) -> Vec<String> {
        self.lines(&format!("log -{count} --format=%s"))
    }

    /// The subjects of the newest commits on the main branch of the monorepo.
    pub fn pushed_subjects(&self, count: usize) -> Vec<String> {
        let log = self.mono(&format!("log -{count} --format=%s main"));

        log.lines().map(str::to_string).collect()
    }

    /// The branch line of `git status`, and a line for every file that is not clean.
    pub fn status(&self) -> Vec<String> {
        self.lines("status --porcelain -b")
    }

    /// Checks that the branch is on the monorepo's own commit, in the workspace's layout, and in
    /// step with origin.
    pub fn assert_settled(&self) {
        assert_eq!(self.head(), self.tip("main"));
        assert_eq!(self.status(), ["## main...origin/main"]);
        assert!(!self.exists("projects"));
    }
}
