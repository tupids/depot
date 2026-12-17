use brawl_server_schema::{Schema, migrate};

use crate::common::*;

on_databases!(an_undone_migration_can_be_applied_again);
async fn an_undone_migration_can_be_applied_again(brawl: Brawl) {
    let mut opened = brawl.services.open().await.unwrap();
    let newest = migrate(&mut opened.db.schema).await.unwrap();
    let events_newest = migrate(&mut opened.events).await.unwrap();

    while opened.db.schema.undo().await.unwrap().is_some() {}
    while opened.events.undo().await.unwrap().is_some() {}
    assert_eq!(opened.db.schema.found().await.unwrap(), 0);
    assert_eq!(opened.events.found().await.unwrap(), 0);

    // These create every table again, which fails if an undo left one behind.
    assert_eq!(migrate(&mut opened.db.schema).await.unwrap(), newest);
    assert_eq!(migrate(&mut opened.events).await.unwrap(), events_newest);
}
