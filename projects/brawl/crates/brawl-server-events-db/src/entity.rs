//! The tables topics and queues are kept in.

/// One published message. The rows in `seq` order are what every copy of the server reads.
pub mod event {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "events")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub seq: i64,

        pub topic: String,

        #[sea_orm(column_type = "Blob")]
        pub message: Vec<u8>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

/// One job of a queue, which is deleted once a worker has finished it.
pub mod job {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "event_jobs")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub queue: String,

        #[sea_orm(primary_key, auto_increment = false)]
        pub seq: i64,

        #[sea_orm(column_type = "Blob")]
        pub job: Vec<u8>,

        /// The time, in milliseconds since 1970, from which a worker may take the job.
        /// Taking it moves this ahead by the lease, so a worker that stops gives the job
        /// back.
        pub visible_at: i64,

        /// The number of times a worker took the job.
        pub tries: i64,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

/// The dead letter queue: a job that was taken too often without being finished, moved
/// here from `event_jobs` with the `seq` it had there. Nothing takes a job from here.
pub mod dead_job {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "event_dead_jobs")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub queue: String,

        #[sea_orm(primary_key, auto_increment = false)]
        pub seq: i64,

        #[sea_orm(column_type = "Blob")]
        pub job: Vec<u8>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

/// A number that only goes up: `events` for the `seq` of the newest event, and
/// `queue:<name>` for the newest job of a queue.
///
/// Taking the next number locks the row until the transaction commits. That makes events
/// visible in `seq` order, so a reader that has seen `seq` 5 is never passed by a `seq` 4.
/// It also lets one worker at a time pick a job from a queue.
pub mod counter {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "event_counters")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub name: String,

        pub value: i64,
    }

    impl ActiveModelBehavior for ActiveModel {}
}
