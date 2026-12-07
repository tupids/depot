//! The error handling examples in `docs/src/errors.md`, as real responses.

use http_body_util::BodyExt;
use tinc::TincService;
use tonic_types::{ErrorDetails, StatusExt};
use tower::Service;

mod pb {
    #![allow(clippy::all)]
    tinc::include_proto!("errors");
}

const KNOWN_ID: &str = "8c6fc1f4-5bd0-4f53-9b46-2e2a5b0c4d1a";

struct Accounts;

#[tonic::async_trait]
impl pb::accounts_server::Accounts for Accounts {
    async fn create_account(
        &self,
        request: tonic::Request<pb::CreateAccountRequest>,
    ) -> tonic::Result<tonic::Response<pb::Account>> {
        let request = request.into_inner();
        if request.username == "taken" {
            let mut details = ErrorDetails::new();
            details.add_bad_request_violation("username", "this username is already in use");
            return Err(tonic::Status::with_error_details(
                tonic::Code::AlreadyExists,
                "account exists",
                details,
            ));
        }

        Ok(tonic::Response::new(pb::Account {
            id: KNOWN_ID.into(),
            username: request.username,
        }))
    }

    async fn get_account(
        &self,
        request: tonic::Request<pb::GetAccountRequest>,
    ) -> tonic::Result<tonic::Response<pb::Account>> {
        let id = request.into_inner().id;
        if id != KNOWN_ID {
            let mut details = ErrorDetails::new();
            details.set_resource_info("account", &id, "", "no account has this id");
            details.add_help_link("list accounts", "https://example.com/docs/accounts");
            return Err(tonic::Status::with_error_details(
                tonic::Code::NotFound,
                "account not found",
                details,
            ));
        }

        Ok(tonic::Response::new(pb::Account {
            id,
            username: "troy".into(),
        }))
    }
}

/// Sends a REST request and renders the status and the pretty-printed JSON body.
async fn rest(method: &str, uri: &str, content_type: Option<&str>, body: &str) -> String {
    let mut router = pb::accounts_tinc::AccountsTinc::new(Accounts).into_router();
    let mut request = http::Request::builder().method(method).uri(uri);
    if let Some(content_type) = content_type {
        request = request.header(http::header::CONTENT_TYPE, content_type);
    }

    let request = request
        .body(http_body_util::Full::new(bytes::Bytes::from(
            body.to_owned(),
        )))
        .unwrap();
    let response = router.call(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    format!("{status}\n{}", serde_json::to_string_pretty(&json).unwrap())
}

const JSON: Option<&str> = Some("application/json");

#[tokio::test]
async fn invalid_json() {
    let body = r#"{
        "username": 42,
        "email": "troy@example.com",
        "nickname": "t",
        "address": { "city": "Oslo", "country": "NO" },
        "tags": [],
        "limits": {}
    }"#;
    insta::assert_snapshot!(rest("POST", "/accounts", JSON, body).await, @r#"
    400 Bad Request
    {
      "code": "400",
      "details": {
        "request": {
          "violations": [
            {
              "description": "invalid type: integer `42`, expected a string at line 2 column 23",
              "field": "username"
            },
            {
              "description": "unknown field",
              "field": "nickname"
            },
            {
              "description": "value must be at least `3` characters long",
              "field": "username"
            },
            {
              "description": "missing field",
              "field": "age"
            }
          ]
        }
      },
      "message": "bad request"
    }
    "#);
}

#[tokio::test]
async fn failed_rules() {
    let body = r#"{
        "username": "ab",
        "email": "not-an-email",
        "age": 16,
        "address": { "city": "", "country": "NOR" },
        "tags": ["new", ""],
        "limits": { "daily": -5 }
    }"#;
    insta::assert_snapshot!(rest("POST", "/accounts", JSON, body).await, @r#"
    400 Bad Request
    {
      "code": "400",
      "details": {
        "request": {
          "violations": [
            {
              "description": "value must be at least `3` characters long",
              "field": "username"
            },
            {
              "description": "value must be a valid email address",
              "field": "email"
            },
            {
              "description": "value must be greater than or equal to `18`",
              "field": "age"
            },
            {
              "description": "value must be at least `1` characters long",
              "field": "address.city"
            },
            {
              "description": "value must be exactly `2` characters long",
              "field": "address.country"
            },
            {
              "description": "value must be at least `1` characters long",
              "field": "tags[1]"
            },
            {
              "description": "value must be greater than or equal to `0`",
              "field": "limits[\"daily\"]"
            }
          ]
        }
      },
      "message": "bad request"
    }
    "#);
}

#[tokio::test]
async fn message_rule() {
    let body = r#"{
        "username": "troy@example.com",
        "email": "troy@example.com",
        "age": 30,
        "address": { "city": "Oslo", "country": "NO" },
        "tags": [],
        "limits": {}
    }"#;
    insta::assert_snapshot!(rest("POST", "/accounts", JSON, body).await, @r#"
    400 Bad Request
    {
      "code": "400",
      "details": {
        "request": {
          "violations": [
            {
              "description": "a username cannot be its own email"
            }
          ]
        }
      },
      "message": "bad request"
    }
    "#);
}

#[tokio::test]
async fn malformed_body() {
    insta::assert_snapshot!(rest("POST", "/accounts", JSON, r#"{ "username": "troy", "#).await, @r#"
    400 Bad Request
    {
      "code": "400",
      "message": "failed to deserialize body: EOF while parsing a value at line 1 column 22"
    }
    "#);
    insta::assert_snapshot!(rest("POST", "/accounts", Some("text/plain"), "troy").await, @r#"
    400 Bad Request
    {
      "code": "400",
      "message": "content-type header is not application/json"
    }
    "#);
}

#[tokio::test]
async fn path_parameter() {
    insta::assert_snapshot!(rest("GET", "/accounts/123", None, "").await, @r#"
    400 Bad Request
    {
      "code": "400",
      "details": {
        "request": {
          "violations": [
            {
              "description": "value must be a valid uuid",
              "field": "id"
            }
          ]
        }
      },
      "message": "bad request"
    }
    "#);
}

#[tokio::test]
async fn service_errors() {
    let body = r#"{
        "username": "taken",
        "email": "troy@example.com",
        "age": 30,
        "address": { "city": "Oslo", "country": "NO" },
        "tags": [],
        "limits": {}
    }"#;
    insta::assert_snapshot!(rest("POST", "/accounts", JSON, body).await, @r#"
    409 Conflict
    {
      "code": "409",
      "details": {
        "request": {
          "violations": [
            {
              "description": "this username is already in use",
              "field": "username"
            }
          ]
        }
      },
      "message": "account exists"
    }
    "#);
    let unknown = "/accounts/00000000-0000-4000-8000-000000000000";
    insta::assert_snapshot!(rest("GET", unknown, None, "").await, @r#"
    404 Not Found
    {
      "code": "404",
      "details": {
        "help": [
          {
            "description": "list accounts",
            "url": "https://example.com/docs/accounts"
          }
        ],
        "resource": {
          "description": "no account has this id",
          "name": "00000000-0000-4000-8000-000000000000",
          "type": "account"
        }
      },
      "message": "account not found"
    }
    "#);
}

#[tokio::test]
async fn grpc_validation() {
    let mut client = pb::accounts_client::AccountsClient::new(
        pb::accounts_server::AccountsServer::new(Accounts),
    );
    let request = pb::CreateAccountRequest {
        username: "ab".into(),
        email: "not-an-email".into(),
        age: 16,
        address: Some(pb::Address {
            city: "Oslo".into(),
            country: "NO".into(),
        }),
        tags: vec![],
        limits: [("daily".to_owned(), -5)].into(),
    };

    let status = client.create_account(request).await.unwrap_err();
    let violations = status
        .get_details_bad_request()
        .unwrap()
        .field_violations
        .iter()
        .map(|v| format!("{}: {}", v.field, v.description))
        .collect::<Vec<_>>()
        .join("\n");
    insta::assert_snapshot!(format!("{:?} {}\n{violations}", status.code(), status.message()), @r#"
    InvalidArgument bad request
    username: value must be at least `3` characters long
    email: value must be a valid email address
    age: value must be greater than or equal to `18`
    limits["daily"]: value must be greater than or equal to `0`
    "#);
}
