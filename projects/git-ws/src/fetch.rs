//! Fetching the monorepo and giving its commits their stand-ins.

use std::collections::{HashMap, HashSet};
use std::io::{IsTerminal, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anstream::eprint;
use anyhow::{Context, Result, anyhow, bail};
use gix::ObjectId;
use gix::objs::{Kind, Write as _};
use gix::refs::transaction::RefEdit;
use gix::revision::walk::Sorting;

use crate::journal::refuse_half_switched;
use crate::layout::has_folder;
use crate::repo::{
    FETCH, HEADS, MONO, NAMESPACE, REMOTE, Repo, TARGETS, confirm, delete_ref, git_command,
    parse_id, ref_changes, set_ref, step, tag, text, to_stderr, trace_command,
};
use crate::worktrees;

/// Fetches refspecs from the monorepo, one on each line. `options` say how far back the history
/// goes. A loud fetch shows git's own progress.
fn fetch(repo: &Repo, options: &[&str], refspecs: &str, loud: bool) -> Result<()> {
    let mut args = vec!["fetch", "--no-write-fetch-head"];

    if !loud {
        args.push("-q");
    }

    args.extend(options);
    args.extend(["--stdin", REMOTE]);

    if !loud {
        repo.output(&args, Some(refspecs.as_bytes()))?;

        return Ok(());
    }

    let mut command = repo.command();

    command.args(&args);
    command.stdin(Stdio::piped()).stdout(to_stderr()?);

    let started = Instant::now();
    let mut child = command.spawn()?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(refspecs.as_bytes())?;
    }

    let status = child.wait()?;

    trace_command(&command, started);

    if !status.success() {
        bail!("the fetch from the monorepo failed");
    }

    Ok(())
}

struct Row {
    commit: ObjectId,
    date: i64,
    parents: Vec<ObjectId>,
}

/// The fetched history of a branch, newest first.
fn history(repo: &Repo, name: &str) -> Result<Vec<Row>> {
    let tip = repo
        .find_ref(name)?
        .with_context(|| format!("{name} was not fetched"))?;
    let mut rows = Vec::new();

    for info in repo
        .git
        .rev_walk([tip])
        .sorting(Sorting::ByCommitTime(Default::default()))
        .all()?
    {
        let info = info?;

        rows.push(Row {
            commit: info.id,
            date: info.commit_time(),
            parents: info.parent_ids.iter().copied().collect(),
        });
    }

    Ok(rows)
}

/// The date that keeps about `depth` commits of the branch of the workspace.
fn date_of_depth(repo: &Repo, depth: usize) -> Result<i64> {
    // A count of commits, given again on every fetch, would cut local commits off from the
    // monorepo once it moved by more than that count. So the count is only used here, to find
    // the date that keeps that many commits of the branch of the workspace.
    let branch = repo
        .config("ws.branch")
        .context("this workspace does not know its branch. Make it again with `git ws clone`")?;
    let head = format!("{MONO}{branch}");
    let spec = format!("+refs/heads/{branch}:{head}");

    step(&format!(
        "finding the date of the last {depth} commits of {branch}"
    ));

    // `git fetch --depth` counts steps back from the tip, and every merge on the way adds a
    // whole side branch. --depth=1000 reaches 1.47 of the 1.5 million commits of Linux. So the
    // steps are doubled until enough commits are there.
    // shortcut: one connection per doubling, 10 for --depth 1000 on a history without merges.
    // Upgrade to larger jumps if that is slow on a real host.
    let mut steps = 1;
    let mut rows = history(repo, &head)?;

    // Git removes the file once the history is complete, and then there is nothing older.
    while rows.len() < depth && Path::new(&repo.common).join("shallow").exists() {
        steps *= 2;

        let depth = format!("--depth={steps}");

        fetch(repo, &["--no-tags", &depth], &spec, false)?;
        rows = history(repo, &head)?;
    }

    let tip = rows.first().context("the branch has no commits")?;
    let date: HashMap<ObjectId, i64> = rows.iter().map(|row| (row.commit, row.date)).collect();
    let parents: HashMap<ObjectId, &[ObjectId]> = rows
        .iter()
        .map(|row| (row.commit, row.parents.as_slice()))
        .collect();

    // True if `git fetch --shallow-since=cut` leaves at least the wanted number of commits.
    let kept = |cut: i64| {
        let mut seen = HashSet::from([tip.commit]);
        let mut todo = vec![tip.commit];

        while let Some(commit) = todo.pop() {
            let below = parents.get(&commit).copied().unwrap_or_default();

            // Git cuts a commit off from all of its parents when one of them is older than
            // the date.
            if below
                .iter()
                .all(|parent| date.get(parent).is_some_and(|date| *date >= cut))
            {
                todo.extend(below.iter().filter(|parent| seen.insert(**parent)));
            }
        }

        seen.len() >= depth
    };

    let mut cuts: Vec<i64> = date
        .values()
        .copied()
        .filter(|date| *date <= tip.date)
        .collect();

    cuts.sort_unstable_by(|a, b| b.cmp(a));
    cuts.dedup();

    // An older date keeps more commits, so the newest date that keeps enough is found by
    // bisection.
    let at = cuts.partition_point(|cut| !kept(*cut)).min(cuts.len() - 1);

    Ok(cuts[at])
}

/// Stores the date that the history of a shallow workspace goes back to, from --since or --depth.
pub fn set_cut(repo: &mut Repo, since: Option<&str>, depth: Option<usize>) -> Result<()> {
    let since = match (since, depth) {
        (Some(since), _) => {
            let now = gix::date::ZonedDateTime::now();
            let parsed = gix::date::parse(since, Some(now));

            parsed.map_err(|_| anyhow::anyhow!("cannot read the date '{since}'. Use a form like '6 months ago' or 2025-01-31"))?.seconds
        }
        (None, Some(depth)) => date_of_depth(repo, depth)?,
        (None, None) => bail!("give --since or --depth"),
    };

    // `git ws fetch` never makes the history shorter.
    let old = repo
        .config("ws.since")
        .and_then(|old| old.parse::<i64>().ok());
    let since = old.map_or(since, |old| old.min(since));
    let offset = gix::date::Time::now_local_or_utc().offset;
    let day = gix::date::Time::new(since, offset).format_or_unix(gix::date::time::format::SHORT);

    repo.set_config(&[("ws.since", &since.to_string())])?;
    step(&format!("fetching the commits since {day}"));

    Ok(())
}

/// Fetches the branches that the workspace tracks from the monorepo. Returns the names of all
/// branches of the monorepo. `everything` is for a first fetch, which can be large. `options`
/// are options of `git fetch` that the user gave.
pub fn fetch_mono(repo: &Repo, everything: bool, options: &[String]) -> Result<Vec<String>> {
    // The list comes first, so a fetch with nothing new makes one connection. It also names
    // the branches that are not tracked, which upload_pack offers as placeholders.
    let listing = text(repo.output(&["ls-remote", REMOTE, "refs/heads/*"], None)?)?;
    let all: Vec<(&str, ObjectId)> = listing
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(tip, name)| Ok((name, parse_id(tip)?)))
        .collect::<Result<_>>()?;
    let branches = all
        .iter()
        .map(|(name, _)| name.trim_start_matches("refs/heads/").to_string())
        .collect();
    let specs = repo.config_all(FETCH);

    // `git clone` writes this pattern unless it was told to take a single branch.
    let every_branch = specs.iter().any(|spec| spec.contains("refs/heads/*"));
    let tracked: HashSet<&str> = specs
        .iter()
        .map(|spec| {
            spec.trim_start_matches('+')
                .split(':')
                .next()
                .unwrap_or_default()
        })
        .collect();

    let tracking =
        |name: &str| format!("{MONO}{}", name.strip_prefix("refs/heads/").unwrap_or(name));

    let local: HashMap<String, ObjectId> = repo.refs(MONO)?.into_iter().collect();

    // A branch that was pushed from the workspace is not in the config, and has its ref.
    let heads: Vec<(&str, ObjectId)> = all
        .iter()
        .filter(|(name, _)| {
            every_branch || tracked.contains(name) || local.contains_key(&tracking(name))
        })
        .copied()
        .collect();
    let mut adopted = Vec::new();
    let project = repo.workspace_path();

    // A branch whose tip is here already needs no download, so it is tracked right away. This is a
    // branch made in the monorepo on a commit of another branch, or pushed from this workspace.
    for (name, tip) in &all {
        if heads.iter().any(|(head, _)| head == name) || !repo.git.has_object(tip) {
            continue;
        }

        let shown = match &project {
            Some(path) => repo.has_project(*tip, path)?,
            None => true,
        };

        if shown {
            adopted.push(set_ref(&tracking(name), *tip, None)?);
        }
    }

    repo.update_refs(adopted)?;

    let offered: HashSet<String> = heads.iter().map(|(name, _)| tracking(name)).collect();
    let gone: Vec<_> = local
        .keys()
        .filter(|name| !offered.contains(*name))
        .map(|name| delete_ref(name))
        .collect::<Result<_>>()?;

    repo.update_refs(gone)?;

    let moved: Vec<&str> = heads
        .iter()
        .filter(|(name, tip)| local.get(&tracking(name)) != Some(tip))
        .map(|(name, _)| *name)
        .collect();
    let refspecs = |names: &[&str]| {
        names
            .iter()
            .map(|name| format!("+{name}:{}\n", tracking(name)))
            .collect::<String>()
    };

    let mut given: Vec<&str> = options.iter().map(String::as_str).collect();

    // An option such as --tags has to reach the monorepo also when no branch has moved.
    let moved = if given.is_empty() {
        moved
    } else {
        heads.iter().map(|(name, _)| *name).collect()
    };

    let Some(since) = repo.config("ws.since") else {
        if !moved.is_empty() {
            fetch(repo, &given, &refspecs(&moved), everything)?;
        }

        return Ok(branches);
    };

    // `git fetch --shallow-since` cannot be used on its own. For a branch whose tip is older
    // than the date it fetches the whole history, and it fails when no other branch has moved.
    // So the tip of every branch that moved is fetched alone first, and only the branches with
    // a tip newer than the cut are then fetched back to it. An older branch keeps just its tip.
    let since: i64 = since.parse().context("ws.since is not a date")?;

    if !moved.is_empty() {
        fetch(repo, &["--no-tags", "--depth=1"], &refspecs(&moved), false)?;
    }

    let wanted = if everything {
        heads.iter().map(|(name, _)| *name).collect()
    } else {
        moved
    };

    let mut fresh = Vec::new();

    for name in wanted {
        let tip = repo
            .find_ref(&tracking(name))?
            .with_context(|| format!("{name} was not fetched"))?;

        if repo.git.find_commit(tip)?.time()?.seconds >= since {
            fresh.push(name);
        }
    }

    if !fresh.is_empty() {
        let depth = format!("--shallow-since={since}");

        // The options of the user come last, so that --tags wins over --no-tags.
        given.splice(0..0, ["--no-tags", &depth]);

        // The first fetch and one for older history can be large, so git shows its own
        // progress for them.
        fetch(repo, &given, &refspecs(&fresh), everything)?;
    }

    Ok(branches)
}

/// Fetches all the history that a shallow workspace left out, and forgets the cut.
pub fn unshallow(repo: &Repo, options: &[String]) -> Result<()> {
    let refspecs: String = repo
        .refs(MONO)?
        .iter()
        .map(|(name, _)| format!("+{}:{name}\n", name.replacen(MONO, "refs/heads/", 1)))
        .collect();
    let mut given = vec!["--unshallow"];

    given.extend(options.iter().map(String::as_str));
    step("fetching the whole history");
    fetch(repo, &given, &refspecs, true)?;

    if repo.config("ws.since").is_some() {
        repo.output(&["config", "--unset", "ws.since"], None)?;
    }

    Ok(())
}

/// A commit without files that stands for a branch of the monorepo that is not fetched, or
/// that the workspace cannot show. With it `git branch -r` lists the branch, and the post-checkout
/// hook fetches the branch or refuses it when the user checks it out.
pub fn placeholder(repo: &Repo, branch: &str) -> Result<ObjectId> {
    let tree = repo.git.write_object(gix::objs::Tree::empty())?.detach();

    // The bytes are the same every time, so a fetch does not move the branch.
    let who = "git ws <git-ws@localhost> 0 +0000";
    let commit = format!(
        "tree {tree}\nauthor {who}\ncommitter {who}\n\n{branch} is not in this workspace. `git checkout {branch}` fetches it, or says that the workspace cannot show it.\n"
    );

    Ok(repo
        .git
        .objects
        .write_buf(Kind::Commit, commit.as_bytes())?)
}

/// Positions in `commits` of the commits that have a folder at `path`.
fn with_folder(
    git: &gix::Repository,
    commits: &[ObjectId],
    path: &str,
    live: bool,
    started: Instant,
) -> Result<Vec<usize>> {
    // Each thread takes this many commits at a time. Taking them one by one would make the
    // threads wait for each other at the shared counter.
    const BATCH: usize = 1024;

    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    let threads = cores.min(commits.len() / BATCH + 1);
    let shared = git.clone().into_sync();
    let next = AtomicUsize::new(0);

    let check = || -> Result<Vec<usize>> {
        let objects = shared.to_thread_local().objects;
        let mut buffer = Vec::new();
        let mut found = Vec::new();

        loop {
            let start = next.fetch_add(BATCH, Ordering::Relaxed);

            if start >= commits.len() {
                return Ok(found);
            }

            for (index, commit) in commits.iter().enumerate().skip(start).take(BATCH) {
                if has_folder(&objects, *commit, path, &mut buffer)? {
                    found.push(index);
                }
            }
        }
    };

    let mut found = std::thread::scope(|scope| -> Result<Vec<usize>> {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(check)).collect();
        let mut found = Vec::new();

        while live && workers.iter().any(|worker| !worker.is_finished()) {
            std::thread::sleep(Duration::from_millis(20));

            if started.elapsed().as_secs() >= 1 {
                let looked = next.load(Ordering::Relaxed).min(commits.len());

                eprint!(
                    "\r{} looked at {looked} of {} commits",
                    tag(),
                    commits.len()
                );
            }
        }

        for worker in workers {
            let part = worker
                .join()
                .map_err(|_| anyhow!("a thread that reads the commits crashed"))?;

            found.extend(part?);
        }

        Ok(found)
    })?;

    found.sort_unstable();

    Ok(found)
}

/// The update of refs/replace/ that `commit` needs for the layout of the project at `path`. That
/// is its stand-in, or the removal of an older one when the commit looks the same in the
/// workspace. Git fails with "replace depth too high" on a ref that replaces a commit with
/// itself. None if the project is not in the commit, or if nothing is to change.
pub fn stand_in(
    repo: &Repo,
    commit: ObjectId,
    parents: &[ObjectId],
    path: &str,
) -> Result<Option<RefEdit>> {
    let Some(tree) = repo.workspace_tree(commit, path)? else {
        return Ok(None);
    };

    let stand_in = repo.rewrite(commit, tree, parents)?;
    let name = format!("refs/replace/{commit}");

    if stand_in == commit {
        // A commit at the cut of a shallow workspace has a stand-in without parents. It would
        // hide the older commits after the cut has moved.
        return match repo.stand_in(commit)? {
            Some(_) => Ok(Some(delete_ref(&name)?)),
            None => Ok(None),
        };
    }

    Ok(Some(set_ref(&name, stand_in, None)?))
}

/// Stand-ins in the layout of the project at `path`, for every monorepo commit that is not in
/// `done`. They come back as updates of refs/replace/, and no ref is changed here.
pub fn stand_ins(
    repo: &mut Repo,
    path: &str,
    everything: bool,
    done: &HashSet<ObjectId>,
) -> Result<Vec<RefEdit>> {
    let started = Instant::now();
    let live = std::io::stderr().is_terminal();
    let shallow = Path::new(&repo.common).join("shallow").exists();
    let tips = repo.refs(MONO)?.into_iter().map(|(_, id)| id);

    // The refs that origin offers are only moved after the stand-ins below them exist, so
    // everything under them is done. A shallow workspace is small enough to go through every time.
    let prepared = if everything || shallow {
        Vec::new()
    } else {
        repo.refs(HEADS)?
    };

    // The walk keeps its own handle, because making a stand-in changes what `repo` remembers.
    let git = repo.git.clone();
    let hidden: Vec<ObjectId> = prepared.into_iter().map(|(_, id)| id).collect();
    let mut fresh = Vec::new();
    let mut seen = 0;

    if hidden.is_empty() {
        for info in git.rev_walk(tips).all()? {
            let info = info?;

            // The count only starts once the user has waited a second.
            if live && seen % 5000 == 0 && started.elapsed().as_secs() >= 1 {
                eprint!("\r{} found {seen} commits", tag());
            }

            seen += 1;

            if !done.contains(&info.id) {
                fresh.push((info.id, info.parent_ids.to_vec()));
            }
        }
    } else {
        // A fetch brings few commits, and this walk only looks at those.
        let tips: Vec<ObjectId> = tips.collect();

        for (id, parents) in repo.ahead(&tips, &hidden)? {
            seen += 1;

            if !done.contains(&id) {
                fresh.push((id, parents));
            }
        }
    }

    let ids: Vec<ObjectId> = fresh.iter().map(|(id, _)| *id).collect();
    let mut edits = Vec::new();

    for index in with_folder(&git, &ids, path, live, started)? {
        // A commit at the cut of a shallow workspace has no parents here. With its real ones, git
        // would follow the stand-in to commits that were never fetched.
        let (commit, parents) = &fresh[index];

        if let Some(edit) = stand_in(repo, *commit, parents, path)? {
            edits.push(edit);
        }
    }

    if started.elapsed().as_secs() >= 1 {
        // The count above is on the same line of the terminal, and this takes its place.
        if live {
            eprint!("\r\x1b[K");
        }

        step(&format!(
            "made {} stand-ins for {seen} commits in {}s",
            edits.len(),
            started.elapsed().as_secs()
        ));
    }

    Ok(edits)
}

/// Gives every monorepo commit that has no stand-in yet one in the workspace's layout. `redo` names
/// commits that get a new one, which are the commits at the cut of a shallow workspace after the
/// cut moved. They get their parents back.
pub fn project(repo: &mut Repo, everything: bool, redo: &HashSet<ObjectId>) -> Result<()> {
    // Each worktree has a view of its own, and every view needs stand-ins.
    for dir in worktrees::dirs(repo)? {
        let mut viewer = Repo::new(&dir)?;

        // Without a project the whole monorepo is shown, and no commit needs a stand-in.
        let Some(path) = viewer.workspace_path() else {
            continue;
        };

        // A commit is done in this view once it has a stand-in or a copy here. With one worktree
        // those are the refs under refs/replace/.
        let prefix = if worktrees::linked(&viewer)? {
            TARGETS
        } else {
            "refs/replace/"
        };
        let done: HashSet<ObjectId> = viewer
            .ref_names(prefix)?
            .iter()
            .filter_map(|name| parse_id(name.rsplit('/').next()?).ok())
            .filter(|id| !redo.contains(id))
            .collect();
        let edits = stand_ins(&mut viewer, &path, everything, &done)?;

        worktrees::write_stand_ins(&viewer, edits)?;
    }

    Ok(())
}

/// Moves the branches that origin offers onto the tips of the monorepo. `branches` names every
/// branch of the monorepo. A branch that is not fetched, or that the workspace cannot show, is
/// offered as a placeholder.
pub fn offer(repo: &Repo, branches: &[String]) -> Result<()> {
    // Worktrees with views of their own share these branches. Each is offered as it is, and the
    // reference-transaction hook refuses a move onto a commit that the view of a worktree cannot
    // show.
    let path = if worktrees::linked(repo)? {
        None
    } else {
        repo.workspace_path()
    };
    let tips: HashMap<String, ObjectId> = repo
        .refs(MONO)?
        .into_iter()
        .map(|(name, tip)| (name.replacen(MONO, "", 1), tip))
        .collect();
    let shown: HashMap<String, ObjectId> = repo.refs(HEADS)?.into_iter().collect();

    // The reason that the workspace cannot show a commit, if there is one.
    let broken = |commit: ObjectId| -> Result<Option<String>> {
        let Some(path) = &path else {
            return Ok(None);
        };

        if !repo.shows(commit, path)? {
            return Ok(Some(format!("/{path} is not in it")));
        }

        let checked = repo.check_project(commit, path);

        Ok(checked.err().map(|error| format!("{error:#}")))
    };

    let mut names: Vec<&String> = branches.iter().chain(tips.keys()).collect();

    names.sort();
    names.dedup();

    let mut offered = HashSet::new();
    let mut edits = Vec::new();

    for branch in names {
        let head = format!("{HEADS}{branch}");
        let old = shown.get(&head).copied();
        let tip = tips.get(branch).copied();
        let reason = match tip {
            Some(tip) => broken(tip)?,
            None => None,
        };

        let mut target = match (tip, &reason) {
            (Some(tip), None) => tip,
            _ => placeholder(repo, branch)?,
        };

        // A pull of a commit that the workspace cannot show would leave the folder without its
        // project. The branch stays on the last commit that the workspace can show, so the pull
        // brings nothing.
        let last = match old {
            Some(old) if reason.is_some() && Some(old) != tip && broken(old)?.is_none() => {
                Some(old)
            }
            _ => None,
        };

        if let Some(last) = last {
            target = last;
            step(&format!(
                "{branch} stays at {}, because its newer commits cannot be shown: {}. Run `git ws stop` for the whole monorepo",
                last.to_hex_with_len(7),
                reason.unwrap_or_default()
            ));
        }

        if old != Some(target) {
            edits.push(set_ref(&head, target, None)?);
        }

        offered.insert(head);
    }

    for name in shown.keys().filter(|name| !offered.contains(*name)) {
        edits.push(delete_ref(name)?);
    }

    repo.update_refs(edits)
}

/// Gives the clone the branches of origin as a fetch from it would, without the fetch.
pub fn copy_offer(repo: &Repo) -> Result<()> {
    let offered: HashMap<String, ObjectId> = repo
        .refs(HEADS)?
        .into_iter()
        .map(|(name, id)| (name.replacen(HEADS, "refs/remotes/origin/", 1), id))
        .collect();
    let had: HashMap<String, ObjectId> = repo.refs("refs/remotes/origin/")?.into_iter().collect();

    repo.update_refs(ref_changes(&had, &offered)?)
}

/// Downloads the file contents under `tree` that are not here. A workspace made from a URL only has
/// the files it has shown so far, and the whole monorepo can be many times that, so a person is
/// asked first.
pub fn download(repo: &Repo, tree: ObjectId) -> Result<()> {
    let tree = tree.to_string();
    let listing = text(repo.output(&["rev-list", "--objects", "--missing=print", &tree], None)?)?;
    let missing: String = listing
        .lines()
        .filter_map(|line| line.strip_prefix('?'))
        .map(|id| format!("{id}\n"))
        .collect();

    if missing.is_empty() {
        return Ok(());
    }

    let count = missing.lines().count();
    let files = if count == 1 {
        "file that is"
    } else {
        "files that are"
    };

    step(&format!("downloading {count} {files} not here yet"));
    confirm(false)?;

    // Git fetches a single missing file with this setting too. Without it, the fetch first
    // tells the host about the commits that are here, which takes long on a large history.
    let fetch = [
        "-c",
        "fetch.negotiationAlgorithm=noop",
        "fetch",
        "-q",
        "--no-tags",
        "--no-write-fetch-head",
        "--stdin",
        REMOTE,
    ];

    repo.output(&fetch, Some(missing.as_bytes()))?;

    Ok(())
}

/// Fetches the monorepo, prepares its new commits, and offers its branches as they are.
pub fn upload_pack(dir: &str) -> Result<()> {
    refuse_half_switched(dir)?;

    let mut repo = Repo::new(dir)?;
    let branches = fetch_mono(&repo, false, &[])?;

    // A push that the client never settled must not keep the reference-transaction hook busy.
    std::fs::remove_file(Path::new(dir).join("ws-settle")).ok();
    project(&mut repo, false, &HashSet::new())?;
    offer(&repo, &branches)?;

    let mut serve = git_command();

    serve
        .env("GIT_NAMESPACE", NAMESPACE)
        .args(["upload-pack", dir]);

    Err(serve.exec().into())
}
