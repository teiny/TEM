use super::*;
use std::{fs, path::Path};

fn batch(direction: Direction, local: &Path, names: &[&str]) -> Batch {
    Batch {
        direction,
        local: local.to_owned(),
        remote: "/".into(),
        names: names.iter().map(|name| name.to_string()).collect(),
    }
}

// Require a terminal result per file, and the final byte count even for empty files.
async fn check_results(events: Receiver<TransferEvent>, expected: &[Result<u64, TransferError>]) {
    let mut bytes_seen = vec![None; expected.len()];
    let mut finished = vec![false; expected.len()];
    while let Ok(event) = events.recv().await {
        match event {
            TransferEvent::Progress {
                index,
                bytes,
                total,
            } => {
                assert!(!finished[index]);
                assert!(bytes_seen[index].is_none_or(|prev| prev <= bytes));
                if let Ok(size) = expected[index] {
                    assert_eq!(total, Some(size));
                    assert!(bytes <= size);
                }
                bytes_seen[index] = Some(bytes);
            }
            TransferEvent::Finished { index, result } => {
                assert!(!finished[index]);
                assert_eq!(result, expected[index].map(|_| ()), "file {index}");
                if let Ok(size) = expected[index] {
                    assert_eq!(bytes_seen[index], Some(size));
                }
                finished[index] = true;
            }
        }
    }
    assert!(finished.into_iter().all(|done| done));
}

#[tokio::test]
async fn batch_round_trip_reports_progress_and_keeps_the_shell_interactive() {
    timeout(Duration::from_secs(30), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let (started, writing) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        let service = Service::with_pauses(None, Some((started, paused)));
        let (shell, events, session) = server.shell(Terminal::Echo(1), service).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-1\r\nSIZE-80x25\r\n").await;
        assert_eq!(list(&shell, "/").await.unwrap().entries.len(), 4);

        let names = ["binary.bin", "中文 文件.txt", "empty", "plain.txt"];
        let contents = [
            (0..100_003).map(|n| n as u8).collect::<Vec<u8>>(),
            "带中文的内容\r\n".as_bytes().to_vec(),
            vec![],
            b"hello".to_vec(),
        ];
        let sizes = contents.each_ref().map(|data| Ok(data.len() as u64));
        for (name, data) in names.iter().zip(&contents) {
            fs::write(dir.path().join(name), data).unwrap();
        }
        let (updates, _upload) = shell
            .transfer(batch(Direction::Upload, dir.path(), &names))
            .unwrap();
        // The second WRITE is blocked, so this proves progress is observable before completion.
        writing.await.unwrap();
        loop {
            let TransferEvent::Progress {
                index: 0,
                bytes,
                total,
            } = updates.recv().await.unwrap()
            else {
                panic!("missing in-flight upload progress")
            };
            assert_eq!(total, Some(contents[0].len() as u64));
            if bytes > 0 {
                assert!(bytes < contents[0].len() as u64);
                break;
            }
        }
        // The mock server handles SFTP requests serially. The shell must still reply first.
        let listing = shell.list("/中文 目录".into()).unwrap();
        shell.write(b"echo active\r");
        expect_output(&events, "echo active\r").await;
        resume.send(()).unwrap();
        assert_eq!(listing.recv().await.unwrap().unwrap().entries.len(), 1);
        check_results(updates, &sizes).await;
        shell.close_files();
        let files = list(&shell, "/").await.unwrap().entries;
        assert_eq!(files.len(), 4 + names.len());
        for name in names {
            assert!(
                files
                    .iter()
                    .any(|entry| entry.name == name && entry.regular)
            );
        }

        let dest = dir.path().join("下载 目录");
        fs::create_dir(&dest).unwrap();
        let (updates, _download) = shell
            .transfer(batch(Direction::Download, &dest, &names))
            .unwrap();
        check_results(updates, &sizes).await;
        for (name, data) in names.iter().zip(contents) {
            assert_eq!(fs::read(dest.join(name)).unwrap(), data);
        }
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("batch transfer or concurrent shell stalled");
}

#[tokio::test]
async fn existing_files_are_preserved_and_cancelling_leaves_no_partial_upload() {
    timeout(Duration::from_secs(20), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let (started, writing) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        let service = Service::with_pauses(None, Some((started, paused)));
        let (shell, events, session) = server.shell(Terminal::Echo(1), service).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-1\r\nSIZE-80x25\r\n").await;
        let local = dir.path();
        fs::write(local.join("read me.txt"), b"existing local").unwrap();
        fs::write(local.join("ok"), b"ok").unwrap();
        let names = ["read me.txt", "ok"];
        let (updates, _keep) = shell
            .transfer(batch(Direction::Upload, local, &names))
            .unwrap();
        check_results(updates, &[Err(TransferError::Exists), Ok(2)]).await;

        fs::write(local.join("cancel"), vec![1; 100_000]).unwrap();
        fs::write(local.join("queued"), b"unused").unwrap();
        let (updates, cancel) = shell
            .transfer(batch(Direction::Upload, local, &["cancel", "queued"]))
            .unwrap();
        writing.await.unwrap();
        cancel.send(()).await.unwrap();
        resume.send(()).unwrap();
        check_results(updates, &[Err(TransferError::Cancelled); 2]).await;
        assert_eq!(list(&shell, "/").await.unwrap().entries.len(), 5);

        // The first download collides locally; the second must still fetch the original.
        let dest = tempfile::tempdir().unwrap();
        fs::write(dest.path().join("ok"), b"existing local").unwrap();
        let (updates, _keep) = shell
            .transfer(batch(
                Direction::Download,
                dest.path(),
                &["ok", "read me.txt"],
            ))
            .unwrap();
        check_results(updates, &[Err(TransferError::Exists), Ok(13)]).await;
        assert_eq!(
            fs::read(dest.path().join(names[0])).unwrap(),
            b"hello, world!"
        );
        assert_eq!(
            fs::read(dest.path().join(names[1])).unwrap(),
            b"existing local"
        );
        assert_eq!(dest.path().read_dir().unwrap().count(), 2);
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("cancelled transfer stalled");
}
