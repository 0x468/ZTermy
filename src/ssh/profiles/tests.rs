use std::{fs, sync::Barrier, thread};

use super::*;

fn account(user: &str) -> Login {
    Login {
        endpoint: Endpoint::new("host.example", "2244", user).unwrap(),
        auth: Authentication::Password,
        terminal: TerminalOptions::default(),
    }
}

#[test]
fn simultaneous_saves_keep_both_accounts_and_edits_preserve_the_other_login() {
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path();
    let first = account("ops");
    let second = account("deploy");
    let ready = Barrier::new(2);
    thread::scope(|scope| {
        for login in [&first, &second] {
            let ready = &ready;
            scope.spawn(move || {
                ready.wait();
                write(directory, Change::Save(login.clone())).unwrap();
            });
        }
    });
    let original = load(directory).unwrap();
    assert_eq!(original, [second.clone(), first.clone()]);
    assert!(
        write(
            directory,
            Change::Edit {
                before: second.clone(),
                after: first.clone()
            }
        )
        .is_err()
    );
    assert_eq!(load(directory).unwrap(), original);

    let mut renamed = second.clone();
    renamed.endpoint.port = 22;
    write(
        directory,
        Change::Edit {
            before: second.clone(),
            after: renamed.clone(),
        },
    )
    .unwrap();
    assert!(
        write(
            directory,
            Change::Edit {
                before: second,
                after: account("old-draft")
            }
        )
        .is_err()
    );
    write(directory, Change::Remove(first)).unwrap();
    assert_eq!(load(directory).unwrap(), [renamed]);
}

#[test]
fn opening_a_damaged_or_newer_catalog_never_overwrites_it() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("connections.json");
    for contents in [b"[{".as_slice(), br#"{"version":2,"connections":[]}"#] {
        fs::write(&file, contents).unwrap();
        assert!(write(temp.path(), Change::Save(account("ops"))).is_err());
        assert_eq!(fs::read(&file).unwrap(), contents);
    }
}
