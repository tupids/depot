//! The tables of the primary database.
//!
//! Numbers GitHub gives are kept as `i64`, because PostgreSQL has no unsigned integers.

use sea_orm::entity::prelude::*;

pub mod repository {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "repositories")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: Uuid,

        #[sea_orm(unique)]
        pub github_id: i64,

        /// The installation of the GitHub App that brawl reaches the repository through.
        pub installation_id: i64,

        /// The name with its owner, as in `acme/website`.
        pub name: String,

        pub private: bool,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod branch {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "branches")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub repository_id: Uuid,

        #[sea_orm(primary_key, auto_increment = false)]
        pub name: String,

        pub sha: String,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod tag {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "tags")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub repository_id: Uuid,

        #[sea_orm(primary_key, auto_increment = false)]
        pub name: String,

        pub sha: String,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
#[sea_orm(
    rs_type = "String",
    db_type = "String(StringLen::None)",
    rename_all = "snake_case"
)]
pub enum PullRequestState {
    Draft,
    Open,
    Closed,
    Merged,
}

pub mod pull_request {
    use sea_orm::entity::prelude::*;

    use super::PullRequestState;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "pull_requests")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub repository_id: Uuid,

        #[sea_orm(primary_key, auto_increment = false)]
        pub number: i64,

        pub title: String,
        pub state: PullRequestState,
        pub base_branch: String,
        pub base_sha: String,
        pub head_branch: String,
        pub head_sha: String,

        /// The forge makes the merge commit some time after the pull request changes.
        pub merge_sha: Option<String>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

/// A webhook delivery of a forge, kept so that one sent twice is handled once.
pub mod delivery {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "deliveries")]
    pub struct Model {
        /// The id the forge gave the delivery.
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: String,

        pub kind: String,

        /// The body as it was sent, kept only when it could not be read, so it can be read
        /// again by a later build.
        #[sea_orm(column_type = "Text", nullable)]
        pub payload: Option<String>,

        /// The messages the delivery still owes the other copies of the server, as JSON.
        /// They are written with the rows the delivery changed, and cleared once they are
        /// sent, so a server that stops in between leaves them for the next try.
        #[sea_orm(column_type = "Text", nullable)]
        pub unpublished: Option<String>,

        pub received_at: DateTimeUtc,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod user {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "users")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: Uuid,

        #[sea_orm(unique)]
        pub github_id: i64,

        pub login: String,
        pub avatar_url: String,

        /// The last time the `access` rows of the user were read from the forge.
        pub access_checked_at: Option<DateTimeUtc>,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod session {
    use sea_orm::entity::prelude::*;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "sessions")]
    pub struct Model {
        /// The SHA-256 of the token in the cookie, so a copy of this table signs nobody in.
        #[sea_orm(primary_key, auto_increment = false)]
        pub token_hash: String,

        pub user_id: Uuid,

        /// The user's own token for the forge, which lists the repositories they can reach.
        #[sea_orm(column_type = "Text")]
        pub forge_token: String,

        #[sea_orm(column_type = "Text", nullable)]
        pub forge_refresh_token: Option<String>,

        pub expires_at: DateTimeUtc,
    }

    impl ActiveModelBehavior for ActiveModel {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, EnumIter, DeriveActiveEnum)]
#[sea_orm(
    rs_type = "String",
    db_type = "String(StringLen::None)",
    rename_all = "snake_case"
)]
pub enum Permission {
    Read,
    Write,
    Admin,
}

/// A private repository a user can reach, as the forge last said.
pub mod access {
    use sea_orm::entity::prelude::*;

    use super::Permission;

    #[sea_orm::model]
    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "access")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub user_id: Uuid,

        #[sea_orm(primary_key, auto_increment = false)]
        pub repository_id: Uuid,

        pub permission: Permission,
    }

    impl ActiveModelBehavior for ActiveModel {}
}
