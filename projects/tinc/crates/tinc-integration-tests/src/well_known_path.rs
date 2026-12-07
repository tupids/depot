use http_body_util::BodyExt;
use tinc::TincService;
use tower::Service;

mod pb {
    #![allow(clippy::all)]
    tinc::include_proto!("well_known_path");
}

struct Svc;

#[tonic::async_trait]
impl pb::wait_service_server::WaitService for Svc {
    async fn wait(
        &self,
        request: tonic::Request<pb::WaitRequest>,
    ) -> tonic::Result<tonic::Response<pb::WaitResponse>> {
        let request = request.get_ref();
        Ok(pb::WaitResponse {
            result: format!("{:?} {:?}", request.wait, request.at),
        }
        .into())
    }
}

#[tokio::test]
async fn duration_and_timestamp_path_parameters() {
    let mut client = pb::wait_service_tinc::WaitServiceTinc::new(Svc).into_router();
    let req = http::Request::builder()
        .uri("/wait/1.5s/2025-05-04T00:00:00Z")
        .body(http_body_util::Empty::<bytes::Bytes>::new())
        .unwrap();

    let resp = client.call(req).await.unwrap();
    assert_eq!(resp.status(), http::StatusCode::OK);

    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let response: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        response["result"],
        "Some(Duration { seconds: 1, nanos: 500000000 }) Some(Timestamp { seconds: 1746316800, nanos: 0 })"
    );
}
