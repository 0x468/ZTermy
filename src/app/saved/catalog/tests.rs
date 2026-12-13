use std::collections::HashSet;

use ztermy::ssh::{
    Endpoint,
    profiles::{Authentication, Login},
};

use super::{Catalog, Row, Row::Host};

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
    let rows = |query| Catalog::new(&entries, query, &HashSet::new()).rows;
    assert_eq!(rows("Ops@SERVER.invalid"), [Host(1), Host(2), Host(0)]);
    assert_eq!(rows("ops@server.invalid:22"), [Host(2), Host(1)]);
    assert_eq!(
        rows("#prod ops@server.invalid"),
        [Host(2), Host(1), Host(0)]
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
    let catalog = Catalog::new(&entries, "#生产", &collapsed);
    assert_eq!(catalog.rows, [Host(2)]);
    assert_eq!(catalog.matches, 1);
    let catalog = Catalog::new(&entries, " ", &collapsed);
    assert_eq!(catalog.matches, 4);
    assert_eq!(
        catalog.rows,
        [
            header("A", 1),
            header("B", 2),
            Host(0),
            Host(3),
            header("", 1),
            Host(1),
        ]
    );
}

#[test]
fn tag_terms_are_exact_and_must_all_match_the_same_login() {
    let entries = [
        account("ops", "华东", &["Db", "生产"]),
        account("qa", "华东", &["db-test", "生产"]),
        account("dev", "华南", &["db"]),
        account("db", "", &[]),
    ];
    let rows = |query| Catalog::new(&entries, query, &HashSet::new()).rows;
    assert_eq!(rows("#"), [Host(0), Host(1), Host(2)]);
    assert_eq!(rows("华东 DB"), [Host(0), Host(1)]);
    assert_eq!(rows("华东 #DB #生产 22"), [Host(0)]);
    assert!(rows("#db #db-test").is_empty());
    assert_eq!(rows("未分组 db"), [Host(3)]);
}
