use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::common::Test;

/// An sshd on localhost that only accepts a key made for this test.
struct Sshd(Child);

impl Drop for Sshd {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// A monorepo that is reached over ssh, as on a real host. None if sshd is not installed.
fn over_ssh() -> Option<(Test, Sshd)> {
    let path = std::env::var("PATH").unwrap();

    let Some(sshd) = std::env::split_paths(&path)
        .map(|folder| folder.join("sshd"))
        .find(|sshd| sshd.exists())
    else {
        eprintln!("skipped, because sshd is not installed");

        return None;
    };

    let mut t = Test::new();
    let state = t.tmp().join("sshd");
    let state = state.to_str().unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();

    std::fs::create_dir(state).unwrap();

    for name in ["host_key", "client_key"] {
        let mut keygen = Command::new("ssh-keygen");

        keygen.args([
            "-q",
            "-t",
            "ed25519",
            "-N",
            "",
            "-f",
            &format!("{state}/{name}"),
        ]);

        t.run(keygen, true);
    }

    // `restrict` leaves the key able to run commands, which git needs, and nothing else.
    let key = std::fs::read_to_string(format!("{state}/client_key.pub")).unwrap();
    let config = format!(
        "Port {port}\nListenAddress 127.0.0.1\nHostKey {state}/host_key\nPidFile {state}/pid\nAuthorizedKeysFile {state}/authorized_keys\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nUsePAM no\nStrictModes no\nAcceptEnv GIT_PROTOCOL\nSetEnv PATH={path}\n"
    );

    std::fs::write(
        format!("{state}/authorized_keys"),
        format!("restrict {key}"),
    )
    .unwrap();
    std::fs::write(format!("{state}/sshd_config"), config).unwrap();

    // sshd only starts when it is called by its absolute path.
    let mut server = Command::new(sshd);

    server
        .args(["-D", "-e", "-f", &format!("{state}/sshd_config")])
        .stderr(Stdio::null());

    let server = Sshd(server.spawn().unwrap());
    let started = (0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(100));

        TcpStream::connect(("127.0.0.1", port)).is_ok()
    });

    assert!(started, "sshd did not start");

    // The user's own ssh config, agent and known_hosts are kept out of it.
    let ssh = format!(
        "ssh -F /dev/null -o IdentitiesOnly=yes -o IdentityAgent=none -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o SendEnv=GIT_PROTOCOL -i {state}/client_key"
    );

    // A git host has these on. Without them the server ignores the request to leave file
    // contents out.
    t.mono("config uploadpack.allowFilter true");
    t.mono("config uploadpack.allowAnySHA1InWant true");
    t.url = format!("ssh://localhost:{port}{}", t.origin.display());
    t.env.push(("GIT_SSH_COMMAND", ssh));

    Some((t, server))
}

/// True if the workspace has the content of a file of the monorepo.
fn has(t: &Test, name: &str) -> bool {
    let id = t.tip(&format!("main:{name}"));
    let mut command = t.command(&t.workspace, &["cat-file", "-e", &id]);

    command.env("GIT_NO_LAZY_FETCH", "1").stderr(Stdio::null());

    command.status().unwrap().success()
}

#[test]
fn clone_over_ssh_downloads_only_the_files_of_the_workspace() {
    let Some((t, _server)) = over_ssh() else {
        return;
    };

    t.clone("projects/b");

    assert_eq!(t.read(".modules/a/lib.txt"), "a\n");
    assert!(has(&t, "projects/b/main.txt"));
    assert!(!has(&t, "projects/c/secret.txt"));
    assert!(!has(&t, "README.md"));
    t.assert_settled();
}

#[test]
fn pull_and_push_over_ssh() {
    let Some((t, _server)) = over_ssh() else {
        return;
    };

    t.clone("projects/b");
    t.write("main.txt", "b2\n");
    t.commit("over ssh");
    t.upstream_files(&[
        ("projects/c/secret.txt", "c2\n"),
        ("docs/README.md", "docs2\n"),
    ]);

    t.git("pull -q --rebase");
    t.git("push -q");

    assert_eq!(t.pushed("projects/b/main.txt"), "b2");
    assert_eq!(t.read(".workspace/docs/README.md"), "docs2\n");
    assert!(!has(&t, "projects/c/secret.txt"));
    t.assert_settled();
}

#[test]
fn shallow_workspace_over_ssh_fetches_older_history() {
    let Some((t, _server)) = over_ssh() else {
        return;
    };

    // The cut of a shallow workspace is a date, so the commits are dated apart.
    t.upstream_at("2090-01-01T00:00:00", &[("projects/b/main.txt", "b2\n")]);
    t.clone("projects/b --fetch-depth=1");
    assert_eq!(t.git("rev-list --count HEAD"), "1");

    t.git("ws fetch --fetch-depth=50");

    assert_eq!(t.git("rev-list --count HEAD"), "2");
    assert!(!has(&t, "projects/c/secret.txt"));
}

#[test]
fn stop_downloads_the_files_that_the_workspace_left_out() {
    let Some((t, _server)) = over_ssh() else {
        return;
    };

    t.clone("projects/b");
    t.git("ws switch *");

    assert!(has(&t, "projects/c/secret.txt"));
    assert_eq!(t.read("projects/c/secret.txt"), "c\n");
}
