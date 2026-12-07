//! Reading requests and writing error responses for the generated REST handlers.

use std::collections::HashMap;
use std::str::FromStr;

use axum::extract::FromRequestParts;
use axum::response::{IntoResponse, Response};
use bytes::Buf;
use http::StatusCode;
use http_body_util::BodyExt;

use super::{
    BytesLikeTracker, LeafTracker, Tracker, TrackerDeserializer, TrackerSharedState,
    deserialize_tracker_target,
};

/// The JSON body of every error response.
#[derive(Debug, serde_derive::Serialize)]
pub struct HttpErrorResponse<'a> {
    pub message: &'a str,
    #[serde(serialize_with = "serialize_status")]
    pub code: StatusCode,
    #[serde(skip_serializing_if = "is_default")]
    pub details: HttpErrorResponseDetails<'a>,
}

fn serialize_status<S: serde::Serializer>(
    code: &StatusCode,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(code.as_str())
}

impl IntoResponse for HttpErrorResponse<'_> {
    fn into_response(self) -> Response {
        (self.code, axum::Json(self)).into_response()
    }
}

pub(crate) fn error_response(code: StatusCode, message: &str) -> Response {
    HttpErrorResponse {
        message,
        code,
        details: Default::default(),
    }
    .into_response()
}

fn bad_request(message: &str) -> Response {
    error_response(StatusCode::BAD_REQUEST, message)
}

/// The HTTP status for a gRPC code, after the mapping in `google/rpc/code.proto`.
pub fn status_for_code(code: tonic::Code) -> StatusCode {
    match code {
        tonic::Code::Ok => StatusCode::OK,
        // 499 Client Closed Request, which `http` has no constant for.
        tonic::Code::Cancelled | tonic::Code::Aborted => StatusCode::from_u16(499).unwrap(),
        tonic::Code::InvalidArgument | tonic::Code::OutOfRange => StatusCode::BAD_REQUEST,
        tonic::Code::DeadlineExceeded => StatusCode::GATEWAY_TIMEOUT,
        tonic::Code::NotFound => StatusCode::NOT_FOUND,
        tonic::Code::AlreadyExists => StatusCode::CONFLICT,
        tonic::Code::PermissionDenied => StatusCode::FORBIDDEN,
        tonic::Code::ResourceExhausted => StatusCode::TOO_MANY_REQUESTS,
        tonic::Code::FailedPrecondition => StatusCode::PRECONDITION_FAILED,
        tonic::Code::Unimplemented => StatusCode::NOT_IMPLEMENTED,
        tonic::Code::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        tonic::Code::Unauthenticated => StatusCode::UNAUTHORIZED,
        tonic::Code::Unknown | tonic::Code::Internal | tonic::Code::DataLoss => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

pub fn handle_tonic_status(status: &tonic::Status) -> Response {
    use tonic_types::StatusExt;

    let details = status.get_error_details();

    HttpErrorResponse {
        message: status.message(),
        code: status_for_code(status.code()),
        details: HttpErrorResponseDetails::from(&details),
    }
    .into_response()
}

pub fn handle_response_build_error(err: impl std::error::Error) -> Response {
    error_response(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string())
}

fn is_default<T: Default + PartialEq>(t: &T) -> bool {
    t == &T::default()
}

/// The parts of `tonic_types::ErrorDetails` that are set, under shorter names.
#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponseDetails<'a> {
    #[serde(skip_serializing_if = "is_default")]
    pub retry: HttpErrorResponseRetry,
    #[serde(skip_serializing_if = "is_default")]
    pub debug: HttpErrorResponseDebug<'a>,
    #[serde(skip_serializing_if = "is_default")]
    pub quota: Vec<HttpErrorResponseQuotaViolation<'a>>,
    #[serde(skip_serializing_if = "is_default")]
    pub error: HttpErrorResponseError<'a>,
    #[serde(skip_serializing_if = "is_default")]
    pub precondition: Vec<HttpErrorResponsePreconditionViolation<'a>>,
    #[serde(skip_serializing_if = "is_default")]
    pub request: HttpErrorResponseRequest<'a>,
    #[serde(skip_serializing_if = "is_default")]
    pub resource: HttpErrorResponseResource<'a>,
    #[serde(skip_serializing_if = "is_default")]
    pub help: Vec<HttpErrorResponseHelpLink<'a>>,
    #[serde(skip_serializing_if = "is_default")]
    pub localized: HttpErrorResponseLocalized<'a>,
}

/// Maps the items of `list` and keeps those that are not empty.
fn non_empty<'a, T: 'a, U: Default + PartialEq>(
    list: Option<&'a [T]>,
    f: impl Fn(&'a T) -> U,
) -> Vec<U> {
    list.unwrap_or_default()
        .iter()
        .map(f)
        .filter(|item| !is_default(item))
        .collect()
}

impl<'a> From<&'a tonic_types::ErrorDetails> for HttpErrorResponseDetails<'a> {
    fn from(value: &'a tonic_types::ErrorDetails) -> Self {
        let retry_delay = value.retry_info().and_then(|ri| ri.retry_delay);
        let debug = value.debug_info();
        let error = value.error_info();
        let request = value.request_info();
        let resource = value.resource_info();
        let localized = value.localized_message();

        Self {
            retry: HttpErrorResponseRetry {
                after: retry_delay,
                at: retry_delay.map(|delay| chrono::Utc::now() + delay),
            },
            debug: HttpErrorResponseDebug {
                stack: debug.map_or(&[], |d| &d.stack_entries),
                details: debug.map_or("", |d| &d.detail),
            },
            quota: non_empty(value.quota_failure().map(|qf| &qf.violations[..]), |v| {
                HttpErrorResponseQuotaViolation {
                    subject: &v.subject,
                    description: &v.description,
                }
            }),
            error: HttpErrorResponseError {
                reason: error.map_or("", |e| &e.reason),
                domain: error.map_or("", |e| &e.domain),
                metadata: error
                    .into_iter()
                    .flat_map(|e| &e.metadata)
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .filter(|kv| !is_default(kv))
                    .collect(),
            },
            precondition: non_empty(
                value.precondition_failure().map(|pf| &pf.violations[..]),
                |v| HttpErrorResponsePreconditionViolation {
                    type_: &v.r#type,
                    subject: &v.subject,
                    description: &v.description,
                },
            ),
            request: HttpErrorResponseRequest {
                violations: value
                    .bad_request()
                    .into_iter()
                    .flat_map(|br| &br.field_violations)
                    .filter(|v| !v.field.is_empty() && !v.description.is_empty())
                    .map(|v| HttpErrorResponseRequestViolation {
                        field: &v.field,
                        description: &v.description,
                    })
                    .collect(),
                id: request.map_or("", |r| &r.request_id),
                serving_data: request.map_or("", |r| &r.serving_data),
            },
            resource: HttpErrorResponseResource {
                name: resource.map_or("", |r| &r.resource_name),
                type_: resource.map_or("", |r| &r.resource_type),
                owner: resource.map_or("", |r| &r.owner),
                description: resource.map_or("", |r| &r.description),
            },
            help: non_empty(value.help().map(|h| &h.links[..]), |link| {
                HttpErrorResponseHelpLink {
                    description: &link.description,
                    url: &link.url,
                }
            }),
            localized: HttpErrorResponseLocalized {
                locale: localized.map_or("", |l| &l.locale),
                message: localized.map_or("", |l| &l.message),
            },
        }
    }
}

#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponseRetry {
    #[serde(skip_serializing_if = "is_default")]
    pub after: Option<std::time::Duration>,
    #[serde(skip_serializing_if = "is_default")]
    pub at: Option<chrono::DateTime<chrono::Utc>>,
}

#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponseDebug<'a> {
    #[serde(skip_serializing_if = "is_default")]
    pub stack: &'a [String],
    #[serde(skip_serializing_if = "is_default")]
    pub details: &'a str,
}

#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponseQuotaViolation<'a> {
    #[serde(skip_serializing_if = "is_default")]
    pub subject: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub description: &'a str,
}

#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponseError<'a> {
    #[serde(skip_serializing_if = "is_default")]
    pub reason: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub domain: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub metadata: HashMap<&'a str, &'a str>,
}

#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponsePreconditionViolation<'a> {
    #[serde(skip_serializing_if = "is_default", rename = "type")]
    pub type_: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub subject: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub description: &'a str,
}

#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponseRequest<'a> {
    #[serde(skip_serializing_if = "is_default")]
    pub violations: Vec<HttpErrorResponseRequestViolation<'a>>,
    #[serde(skip_serializing_if = "is_default")]
    pub id: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub serving_data: &'a str,
}

#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponseRequestViolation<'a> {
    #[serde(skip_serializing_if = "is_default")]
    pub field: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub description: &'a str,
}

#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponseResource<'a> {
    #[serde(skip_serializing_if = "is_default")]
    pub name: &'a str,
    #[serde(skip_serializing_if = "is_default", rename = "type")]
    pub type_: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub owner: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub description: &'a str,
}

#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponseHelpLink<'a> {
    #[serde(skip_serializing_if = "is_default")]
    pub description: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub url: &'a str,
}

#[derive(Debug, serde_derive::Serialize, Default, PartialEq)]
pub struct HttpErrorResponseLocalized<'a> {
    #[serde(skip_serializing_if = "is_default")]
    pub locale: &'a str,
    #[serde(skip_serializing_if = "is_default")]
    pub message: &'a str,
}

async fn read_body<B>(body: B) -> Result<impl Buf, Response>
where
    B: http_body::Body,
    B::Error: std::fmt::Display,
{
    match body.collect().await {
        Ok(body) => Ok(body.aggregate()),
        Err(err) => Err(bad_request(&format!("failed to read body: {err}"))),
    }
}

pub async fn deserialize_body_json<T, B>(
    parts: &http::request::Parts,
    body: B,
    tracker: &mut T,
    target: &mut T::Target,
    state: &mut TrackerSharedState,
) -> Result<(), Response>
where
    T: for<'de> TrackerDeserializer<'de>,
    B: http_body::Body,
    B::Error: std::fmt::Display,
{
    let Some(content_type) = parts.headers.get(http::header::CONTENT_TYPE) else {
        return Ok(());
    };

    let content_type = content_type
        .to_str()
        .map_err(|_| bad_request("content-type header is not valid utf-8"))?;
    let content_type = mediatype::MediaTypeBuf::from_str(content_type)
        .map_err(|err| bad_request(&format!("content-type header is not valid: {err}")))?;
    if content_type.essence() != mediatype::media_type!(APPLICATION / JSON) {
        return Err(bad_request("content-type header is not application/json"));
    }

    let body = read_body(body).await?;
    let mut de = serde_json::Deserializer::from_reader(body.reader());

    deserialize_tracker_target(state, &mut de, tracker, target)
        .map_err(|err| bad_request(&format!("failed to deserialize body: {err}")))
}

impl<T: BytesLikeTracker + Default> BytesLikeTracker for Option<T>
where
    T::Target: Default,
{
    fn set_target(&mut self, target: &mut Self::Target, buf: impl Buf) {
        self.get_or_insert_default()
            .set_target(target.get_or_insert_default(), buf);
    }
}

pub async fn deserialize_body_bytes<T, B>(
    _: &http::request::Parts,
    body: B,
    tracker: &mut T,
    target: &mut T::Target,
    _: &mut TrackerSharedState,
) -> Result<(), Response>
where
    T: BytesLikeTracker,
    B: http_body::Body,
    B::Error: std::fmt::Display,
{
    tracker.set_target(target, read_body(body).await?);
    Ok(())
}

/// A tracker whose target a text request body can fill.
pub trait TextLikeTracker: Tracker {
    fn set_target(&mut self, target: &mut Self::Target, body: String);
}

impl<T: TextLikeTracker + Default> TextLikeTracker for Option<T>
where
    T::Target: Default,
{
    fn set_target(&mut self, target: &mut Self::Target, body: String) {
        self.get_or_insert_default()
            .set_target(target.get_or_insert_default(), body);
    }
}

impl TextLikeTracker for LeafTracker<String> {
    fn set_target(&mut self, target: &mut String, body: String) {
        *target = body;
    }
}

pub async fn deserialize_body_text<T, B>(
    _: &http::request::Parts,
    body: B,
    tracker: &mut T,
    target: &mut T::Target,
    _: &mut TrackerSharedState,
) -> Result<(), Response>
where
    T: TextLikeTracker,
    B: http_body::Body,
    B::Error: std::fmt::Display,
{
    let mut body = read_body(body).await?;
    let body = String::from_utf8(body.copy_to_bytes(body.remaining()).into())
        .map_err(|err| bad_request(&format!("failed to read body: {err}")))?;
    tracker.set_target(target, body);
    Ok(())
}

pub async fn deserialize_path<T: serde::de::DeserializeOwned + Send>(
    parts: &mut http::request::Parts,
) -> Result<T, Response> {
    match axum::extract::Path::<T>::from_request_parts(parts, &()).await {
        Ok(axum::extract::Path(value)) => Ok(value),
        Err(err) => Err(bad_request(&format!("invalid path: {err}"))),
    }
}

#[allow(clippy::result_large_err)]
pub fn deserialize_query_string<'de, T: TrackerDeserializer<'de>>(
    parts: &'de http::request::Parts,
    tracker: &mut T,
    target: &mut T::Target,
    state: &mut TrackerSharedState,
) -> Result<(), Response> {
    let Some(query_string) = parts.uri.query() else {
        return Ok(());
    };

    serde_qs::Deserializer::new(query_string.as_bytes())
        .and_then(|de| deserialize_tracker_target(state, de, tracker, target))
        .map_err(|err| bad_request(&format!("invalid query string: {err}")))
}
