use anyhow::{Result, anyhow};
use idevice::afc::AfcClient;
use idevice::afc::opcode::AfcFopenMode;
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};

/// Up to `length` bytes of a file from `offset`, fewer at its end.
pub async fn read_range(
    afc: &mut AfcClient,
    path: &str,
    offset: u64,
    length: usize,
) -> Result<Vec<u8>> {
    let failed = |error: &dyn std::fmt::Display| anyhow!("read failed: {path}: {error}");
    let mut file = afc
        .open(path, AfcFopenMode::RdOnly)
        .await
        .map_err(|error| failed(&error))?;
    let mut read = Vec::with_capacity(length);
    let done = async {
        file.seek(SeekFrom::Start(offset)).await?;
        (&mut file).take(length as u64).read_to_end(&mut read).await
    }
    .await;

    // The phone keeps a file open until it is closed.
    file.close().await.map_err(|error| failed(&error))?;
    done.map_err(|error| failed(&error))?;

    Ok(read)
}
