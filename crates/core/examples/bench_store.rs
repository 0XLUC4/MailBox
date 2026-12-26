//! Timings of the hot mail queries on a realistic on-disk mailbox (bodies of ~40 KB):
//! `cargo run --release -p mailbox-core --example bench_store -- <new.db> [messages]`
//! Each query runs on a fresh connection first (cold SQLite cache), then again (warm).

use std::path::Path;
use std::time::Instant;

use chrono::{Duration, TimeZone as _, Utc};
use mailbox_core::{
    Account, Address, Command, Folder, FolderRole, History, Importance, Message, MessageFlags,
    Result, Store,
};

fn seed(store: &Store, count: i64) -> Result<()> {
    let start = Utc
        .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
        .single()
        .unwrap_or_default();
    let mut account = Account {
        id: 0,
        name: "Bench".into(),
        email: "me@example.com".into(),
        color: 0x3b82f6,
    };
    store.save(&mut account)?;
    let mut folders = Vec::new();
    for role in [FolderRole::Inbox, FolderRole::Archive, FolderRole::Trash] {
        let mut folder = Folder {
            id: 0,
            account_id: account.id,
            parent_id: None,
            name: role.as_str().into(),
            role,
            position: 0,
        };
        store.save(&mut folder)?;
        folders.push(folder.id);
    }
    store.transaction(|store| {
        for index in 0..count {
            store.save(&mut Message {
                id: 0,
                account_id: account.id,
                // Half in the Inbox.
                folder_id: folders[[0, 1, 0, 2][index as usize % 4]],
                thread_id: format!("thread-{}", index / 3),
                from: Address::new("Ada Lovelace", format!("ada{}@example.com", index % 50)),
                to: vec![Address::new("Me", "me@example.com")],
                cc: vec![],
                subject: format!("Subject number {index}"),
                date: start + Duration::minutes(index),
                preview: "Lorem ipsum dolor sit amet. ".repeat(4),
                body_text: "Lorem ipsum dolor sit amet. ".repeat(150),
                body_html: Some("<td style=\"padding:4px\">Lorem ipsum</td>".repeat(900)),
                flags: MessageFlags {
                    read: index % 10 != 0,
                    ..MessageFlags::default()
                },
                importance: Importance::Normal,
                categories: vec![],
                attachments: vec![],
            })?;
        }
        Ok(())
    })
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "bench.db".into());
    let count = args.next().and_then(|n| n.parse().ok()).unwrap_or(20_000);
    if !Path::new(&path).exists() {
        let started = Instant::now();
        seed(&Store::open(&path)?, count)?;
        println!("seeded {count} messages in {:?}", started.elapsed());
    }
    let started = Instant::now();
    let store = Store::open(&path)?;
    println!("open (and migrate): {:?}", started.elapsed());
    let account = store.list_accounts()?[0].id;
    let inbox = store
        .folder_by_role(account, FolderRole::Inbox)?
        .map_or(0, |folder| folder.id);
    drop(store);

    let time = |label: &str, run: &dyn Fn(&Store) -> Result<usize>| -> Result<()> {
        let store = Store::open(&path)?;
        let started = Instant::now();
        let found = run(&store)?;
        let cold = started.elapsed();
        let started = Instant::now();
        run(&store)?;
        println!(
            "{label}: cold {cold:.1?}, warm {:.1?} ({found})",
            started.elapsed()
        );
        Ok(())
    };
    time("open Inbox (headers)", &|store| {
        Ok(store.list_message_headers(inbox)?.len())
    })?;
    time("open All inboxes (headers)", &|store| {
        Ok(store.list_message_headers(-1)?.len())
    })?;
    time("open Unread (headers)", &|store| {
        Ok(store.list_message_headers(-2)?.len())
    })?;
    time("sync flag snapshot", &|store| {
        Ok(store.message_flags(account)?.len())
    })?;
    time("folder badges", &|store| Ok(store.folder_counts()?.len()))?;
    time("search subject", &|store| {
        Ok(store.search_messages("subject:\"number 77\"", 500)?.len())
    })?;
    time("search text, no match", &|store| {
        Ok(store.search_messages("nomatch", 500)?.len())
    })?;
    time("search is:unread", &|store| {
        Ok(store.search_messages("is:unread", 500)?.len())
    })?;

    let store = Store::open(&path)?;
    let ids = store.unread_ids(inbox)?;
    let mut history = History::new();
    let started = Instant::now();
    history.run(
        &store,
        Command::SetMessageFlags {
            ids: ids.clone(),
            read: Some(true),
            flagged: None,
            pinned: None,
        },
    )?;
    println!("mark {} as read: {:.1?}", ids.len(), started.elapsed());
    let started = Instant::now();
    history.undo(&store)?;
    println!("undo it: {:.1?}", started.elapsed());
    Ok(())
}
