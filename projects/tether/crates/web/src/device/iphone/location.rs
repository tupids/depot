use async_trait::async_trait;

use super::Iphone;
use super::instruments::with;
use crate::views::location::Location;

#[async_trait(?Send)]
impl Location for Iphone {
    async fn put_location(&self, latitude: f64, longitude: f64) -> Result<(), String> {
        with(self.link, &self.id, async |instruments| {
            instruments.put_location(latitude, longitude).await
        })
        .await
    }

    async fn reset_location(&self) -> Result<(), String> {
        with(self.link, &self.id, async |instruments| {
            instruments.reset_location().await
        })
        .await
    }
}
