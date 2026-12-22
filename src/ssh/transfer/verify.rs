//! Read-only recovery after the final rename may have reached the server.
//! Compare against the original byte stream even if the source has since changed.
use super::*;

impl Item<'_> {
    pub(super) async fn verify(
        &self,
        direction: Direction,
        local: &Path,
        remote: &str,
        expected: [u8; 32],
    ) -> Result<(), TransferError> {
        self.events
            .send(TransferEvent::Verifying { index: self.index })
            .await
            .map_err(|_| TransferError::Uncertain)?;
        let observed = match direction {
            Direction::Upload => self.remote_digest(remote).await,
            Direction::Download => self.local_digest(local).await,
        };
        // A mismatch, an unreadable target, or cancellation proves nothing
        // about the original commit. None may unlock a write retry.
        if observed == Ok(expected) {
            Ok(())
        } else {
            Err(TransferError::Uncertain)
        }
    }

    async fn local_digest(&self, path: &Path) -> Result<[u8; 32], TransferError> {
        let (mut file, _) = Self::open_local(path).await?;
        let stamp = local_stamp(Ok(file.metadata().await?))?;
        let mut buffer = vec![0; CHUNK];
        let mut hash = Sha256::new();
        while !self.cancelled() {
            let n = file.read(&mut buffer).await?;
            if n == 0 {
                // The path might now refer to a different file than our open handle.
                if local_stamp(fs::symlink_metadata(path).await)? != stamp {
                    return Err(TransferError::Uncertain);
                }
                return Ok(hash.finalize().into());
            }
            hash.update(&buffer[..n]);
        }
        Err(TransferError::Uncertain)
    }

    async fn remote_digest(&self, path: &str) -> Result<[u8; 32], TransferError> {
        let stamp = self
            .remote_target(path)
            .await?
            .ok_or(TransferError::Uncertain)?;
        let handle = self
            .client
            .open(path, OpenFlags::READ, FileAttributes::default())
            .await?
            .handle;
        let result = async {
            let attrs = self.client.fstat(&handle).await?.attrs;
            if !attrs.is_regular() {
                return Err(TransferError::Uncertain);
            }
            let mut hash = Sha256::new();
            let mut offset = 0u64;
            let size = attrs.size.or(stamp.size);
            while !self.cancelled() {
                let data = match self.client.read(&handle, offset, CHUNK as u32).await {
                    Ok(packet) => packet.data,
                    Err(Error::Status(status)) if status.status_code == StatusCode::Eof => {
                        if size.is_some_and(|n| n != offset) {
                            return Err(TransferError::Uncertain);
                        }
                        return Ok(hash.finalize().into());
                    }
                    Err(error) => return Err(error.into()),
                };
                if data.is_empty() || data.len() > CHUNK {
                    return Err(TransferError::Uncertain);
                }
                offset = offset
                    .checked_add(data.len() as u64)
                    .ok_or(TransferError::Uncertain)?;
                if size.is_some_and(|n| n < offset) {
                    return Err(TransferError::Uncertain);
                }
                hash.update(data);
            }
            Err(TransferError::Uncertain)
        }
        .await;
        self.client.close(handle).await?;
        if self.remote_target(path).await? != Some(stamp) {
            return Err(TransferError::Uncertain);
        }
        result
    }
}
