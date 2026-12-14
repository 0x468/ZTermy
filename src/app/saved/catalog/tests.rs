use std::collections::HashSet;

use ztermy::ssh::{
    Endpoint,
    profiles::{Authentication, Login},
};

use super::{Access, Directory, Records, Row, Row::Host, Scope};

fn directory(entries: impl Into<Vec<Login>>, access: &Access) -> Directory {
    Directory::new(Records::from(entries.into()).into(), access)
}

fn account(user: &str, group: &str, tags: &[&str]) -> Login {
    Login {
        name: String::new(),
        group: group.to_owned(),
        tags: tags.iter().map(|&tag| tag.to_owned()).collect(),
        endpoint: Endpoint::new("server.invalid", "22", user).unwrap(),
        auth: Authentication::Password,
        protected: None,
        terminal: Default::default(),
    }
}

fn header(name: &str, count: usize) -> Row {
    Row::Group {
        name: name.to_owned(),
        count,
    }
}

#[test]
fn enter_prefers_the_actual_user_to_an_alias_or_a_different_case() {
    let mut named = account("reader", "", &["Prod"]);
    named.name = "ops@server.invalid".into();
    let entries = [
        named,
        account("Ops", "", &["prod"]),
        account("ops", "", &["prod"]),
    ];
    let mut access = Access::default();
    access.pinned.insert(entries[2].endpoint.clone());
    access.recent = entries.iter().map(|entry| entry.endpoint.clone()).collect();
    let directory = directory(entries, &access);
    let rows = |query, scope| {
        directory
            .view(query, &HashSet::new(), scope, &access)
            .rows
            .clone()
    };
    assert_eq!(rows("", Scope::All), [Host(2), Host(0), Host(1)]);
    assert_eq!(
        rows("Ops@SERVER.invalid", Scope::All),
        [Host(1), Host(2), Host(0)]
    );
    assert_eq!(
        rows("ops@server.invalid:22", Scope::All),
        [Host(2), Host(1)]
    );
    assert_eq!(
        rows("#prod ops@server.invalid", Scope::Recent),
        [Host(2), Host(1), Host(0)]
    );
    assert_eq!(rows("Ops@server.invalid", Scope::Pinned), [Host(2)]);
}

#[test]
fn quick_connect_keeps_one_row_per_host_and_exact_logins_outrank_shortcuts() {
    let mut alias = account("other", "A", &["db"]);
    alias.name = "ops@server.invalid".into();
    let entries = [
        account("ops", "A", &["db"]),
        account("writer", "B", &["db-test"]),
        alias,
        account("Ops", "A", &["db"]),
        account("admin", "B", &["db"]),
    ];
    let access = Access {
        pinned: HashSet::from([entries[2].endpoint.clone(), entries[4].endpoint.clone()]),
        recent: [3, 4, 1].map(|i| entries[i].endpoint.clone()).into(),
    };
    let directory = directory(entries, &access);
    let order = directory.quick_order(&access);
    assert_eq!(order, [2, 4, 3, 1, 0]);
    assert_eq!(directory.quick_matches(&order, "#DB"), [2, 4, 3, 0]);
    assert_eq!(
        directory.quick_matches(&order, "ops@server.invalid #db"),
        [0, 3, 2]
    );
}

#[test]
fn search_reaches_hidden_hosts_and_clearing_it_restores_the_folded_groups() {
    let entries = [
        account("admin", "B", &[]),
        account("reader", "", &[]),
        account("ops", "A", &["生产"]),
        account("build", "B", &[]),
    ];
    let collapsed = HashSet::from(["A".to_owned()]);
    let mut access = Access::default();
    access.pinned.insert(entries[3].endpoint.clone());
    let directory = directory(entries, &access);
    let catalog = directory.view("#生产", &collapsed, Scope::All, &access);
    assert_eq!(catalog.rows, [Host(2)]);
    assert_eq!(catalog.matches, 1);
    let catalog = directory.view(" ", &collapsed, Scope::All, &access);
    assert_eq!(catalog.matches, 4);
    assert_eq!(
        catalog.rows,
        [
            header("A", 1),
            header("B", 2),
            Host(3),
            Host(0),
            header("", 1),
            Host(1),
        ]
    );
}

#[test]
fn scopes_keep_their_own_order_and_ignore_folds_and_deleted_logins() {
    let entries = [
        account("ops", "A", &["db"]),
        account("qa", "", &[]),
        account("dev", "A", &["db"]),
        account("admin", "A", &["db"]),
    ];
    let collapsed = HashSet::from(["A".to_owned()]);
    let mut access = Access::default();
    access.pinned.insert(entries[2].endpoint.clone());
    access.pinned.insert(entries[1].endpoint.clone());
    access.recent = vec![
        entries[3].endpoint.clone(),
        account("deleted", "", &[]).endpoint,
        entries[1].endpoint.clone(),
        entries[2].endpoint.clone(),
    ];
    let directory = directory(entries, &access);
    let catalog = |scope, query| directory.view(query, &collapsed, scope, &access);
    let recent = catalog(Scope::Recent, "");
    assert!(recent.filtered);
    assert_eq!(recent.matches, 3);
    assert_eq!(recent.rows, [Host(3), Host(1), Host(2)]);
    assert_eq!(catalog(Scope::Recent, "#db").rows, [Host(3), Host(2)]);
    assert_eq!(catalog(Scope::Pinned, "").rows, [Host(1), Host(2)]);
    assert_eq!(catalog(Scope::Pinned, "#db").rows, [Host(2)]);
    assert_eq!(catalog(Scope::All, "#db").rows, [Host(2), Host(0), Host(3)]);
}

#[test]
fn tag_terms_are_exact_and_must_all_match_the_same_login() {
    let entries = [
        account("ops", "华东", &["Db", "生产"]),
        account("qa", "华东", &["db-test", "生产"]),
        account("dev", "华南", &["db"]),
        account("db", "", &[]),
    ];
    let access = Access::default();
    let directory = directory(entries, &access);
    let rows = |query| {
        directory
            .view(query, &HashSet::new(), Scope::All, &access)
            .rows
            .clone()
    };
    assert_eq!(rows("#"), [Host(0), Host(1), Host(2)]);
    assert_eq!(rows("华东 DB"), [Host(0), Host(1)]);
    assert_eq!(rows("华东 #DB #生产 22"), [Host(0)]);
    assert!(rows("#db #db-test").is_empty());
    assert_eq!(rows("未分组 db"), [Host(3)]);
}
