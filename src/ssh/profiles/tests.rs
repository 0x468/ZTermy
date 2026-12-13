use std::{fs, sync::Barrier, thread};

use super::*;
use crate::ssh::Credentials;
use zeroize::Zeroizing;

#[test]
fn saved_password_cannot_be_redirected_by_editing_the_catalog() {
    let temp = tempfile::tempdir().unwrap();
    let password = "示例 & sample\n123";
    let mut login = account("ops");
    login.save_fields(None, password.to_owned().into()).unwrap();
    write(temp.path(), Change::Save(login)).unwrap();
    let mut loaded = load(temp.path()).unwrap().remove(0);
    let serialized = serde_json::to_string(&loaded).unwrap();
    assert!(!serialized.contains("sample"));
    let Credentials::Password(restored) = loaded.prepare(Zeroizing::default(), None).unwrap()
    else {
        panic!("expected password login")
    };
    assert!(restored.as_str() == password);
    let mut manual = account("ops");
    manual
        .prepare(password.to_owned().into(), loaded.protected.as_ref())
        .unwrap();
    assert_eq!(manual, loaded);
    loaded.endpoint.host = "another.invalid".into();
    assert!(loaded.prepare(Zeroizing::default(), None).is_err());
}

#[test]
fn encrypted_key_and_passphrase_survive_removal_of_the_source_file() {
    use russh::keys::{PrivateKey, encode_pkcs8_pem_encrypted, ssh_key::private::Ed25519Keypair};

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sample.key");
    let key = PrivateKey::from(Ed25519Keypair::from_seed(&[19; 32]));
    let passphrase = "temporary test passphrase";
    encode_pkcs8_pem_encrypted(
        &key,
        passphrase.as_bytes(),
        32,
        File::create(&path).unwrap(),
    )
    .unwrap();
    let mut login = account("demo");
    login.auth = Authentication::Key {
        path: path.clone(),
        ask_passphrase: true,
    };
    assert!(login.save_fields(None, "wrong".to_owned().into()).is_err());
    login
        .save_fields(None, passphrase.to_owned().into())
        .unwrap();
    write(temp.path(), Change::Save(login)).unwrap();
    fs::remove_file(path).unwrap();
    let mut loaded = load(temp.path()).unwrap().remove(0);
    let serialized = serde_json::to_string(&loaded).unwrap();
    assert!(!serialized.contains(passphrase) && !serialized.contains("PRIVATE KEY"));
    assert!(!loaded.requires_secret());
    let Credentials::Key(restored) = loaded.prepare(Zeroizing::default(), None).unwrap() else {
        panic!("expected private key login")
    };
    assert_eq!(restored.public_key(), key.public_key());
}

fn account(user: &str) -> Login {
    Login {
        name: String::new(),
        group: String::new(),
        tags: vec![],
        endpoint: Endpoint::new("host.example", "2244", user).unwrap(),
        auth: Authentication::Password,
        protected: None,
        terminal: TerminalOptions::default(),
    }
}

#[test]
fn account_matching_folds_only_dns_host_case() {
    let saved = account("Ops");
    let mut login = saved.clone();
    login.endpoint.host = "HOST.EXAMPLE".into();
    assert!(saved.same_account(&login));
    login.endpoint.user = "ops".into();
    assert!(!saved.same_account(&login));
    login.endpoint.user = "Ops".into();
    login.endpoint.port = 22;
    assert!(!saved.same_account(&login));

    let mut scoped = account("Ops");
    scoped.endpoint.host = "fe80::1%eth0".into();
    let mut other = scoped.clone();
    other.endpoint.host = "fe80::1%ETH0".into();
    assert!(!scoped.same_account(&other));
}

#[test]
fn refresh_observes_same_size_edits_and_rejects_each_read_of_a_broken_file() {
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path();
    let path = directory.join("connections.json");
    let mut revision = Revision::default();
    let original = account("ops");
    write(directory, Change::Save(original.clone())).unwrap();
    let before = path.metadata().unwrap();
    let first = revision.reload(directory).unwrap().unwrap();
    assert!(revision.reload(directory).unwrap().is_none());

    let changed = account("dev");
    write(
        directory,
        Change::Edit {
            before: original,
            after: changed.clone(),
        },
    )
    .unwrap();
    let file = File::options().write(true).open(&path).unwrap();
    file.set_modified(before.modified().unwrap()).unwrap();
    drop(file);
    assert_eq!(path.metadata().unwrap().len(), before.len());
    assert_eq!(revision.reload(directory).unwrap().unwrap(), [changed]);

    fs::write(&path, "{").unwrap();
    assert!(revision.reload(directory).is_err());
    assert!(revision.reload(directory).is_err());
    fs::remove_file(path).unwrap();
    assert!(revision.reload(directory).unwrap().unwrap().is_empty());
    write(directory, Change::Save(first[0].clone())).unwrap();
    assert_eq!(revision.reload(directory).unwrap().unwrap(), first);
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
fn renaming_and_dissolving_a_group_preserves_logins_and_their_credentials() {
    let temp = tempfile::tempdir().unwrap();
    let mut deploy = account("deploy");
    deploy.group = "预发布".into();
    deploy.tags = vec!["数据库".into(), "华东".into()];
    deploy
        .save_fields(None, "sample".to_owned().into())
        .unwrap();
    let mut ops = account("ops");
    ops.group = deploy.group.clone();
    ops.terminal.utf8_locale = true;
    let reader = account("reader");
    for entry in [&deploy, &ops, &reader] {
        write(temp.path(), Change::Save(entry.clone())).unwrap();
    }

    for destination in ["测试", ""] {
        let change = Change::RenameGroup {
            from: deploy.group.clone(),
            to: destination.into(),
        };
        write(temp.path(), change).unwrap();
        deploy.group = destination.into();
        ops.group = destination.into();
        assert_eq!(
            load(temp.path()).unwrap(),
            [deploy.clone(), ops.clone(), reader.clone()]
        );
    }
}

#[test]
fn conflicting_or_stale_group_changes_leave_the_catalog_intact() {
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path();
    for (user, group) in [("deploy", "测试"), ("ops", "生产"), ("reader", "")] {
        let mut entry = account(user);
        entry.group = group.into();
        write(directory, Change::Save(entry)).unwrap();
    }
    let original = load(directory).unwrap();
    for (from, to) in [
        ("测试", "生产"),
        ("测试", "未分组"),
        ("旧名", ""),
        ("", "新组"),
    ] {
        let change = Change::RenameGroup {
            from: from.into(),
            to: to.into(),
        };
        assert!(write(directory, change).is_err());
        assert_eq!(load(directory).unwrap(), original);
    }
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
