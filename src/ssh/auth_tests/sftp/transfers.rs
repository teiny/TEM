use super::*;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

pub(super) fn batch(direction: Direction, local: &Path, names: &[&str]) -> Batch {
    Batch {
        document: false,
        conflict: Default::default(),
        direction,
        local: local.to_owned(),
        remote: "/".into(),
        names: names.iter().map(|name| name.to_string()).collect(),
        folders: Vec::new(),
        parents: Vec::new(),
        verify: None,
    }
}

async fn conflict(updates: &Receiver<TransferEvent>) -> Sender<bool> {
    loop {
        match updates.recv().await.unwrap() {
            TransferEvent::Conflict { index: 0, reply } => return reply,
            TransferEvent::Progress {
                index: 0, bytes: 0, ..
            } => {}
            other => panic!("expected a decision before transferring any bytes, got {other:?}"),
        }
    }
}

// Require a terminal result per file, and the final byte count even for empty files.
pub(super) async fn check_results(
    events: Receiver<TransferEvent>,
    expected: &[Result<u64, TransferError>],
) {
    let mut bytes_seen = vec![None; expected.len()];
    let mut committing = vec![false; expected.len()];
    let mut finished = vec![false; expected.len()];
    while let Ok(event) = events.recv().await {
        match event {
            TransferEvent::Committing { index, .. } => {
                assert!(!finished[index] && !committing[index]);
                committing[index] = true;
            }
            TransferEvent::Renamed { .. }
            | TransferEvent::Discovered { .. }
            | TransferEvent::Conflict { .. }
            | TransferEvent::Verifying { .. } => {
                panic!("unexpected transfer event {event:?}")
            }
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
                assert_eq!(committing[index], result.is_ok());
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
        conflict(&updates).await.send(false).await.unwrap();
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
        conflict(&updates).await.send(false).await.unwrap();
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

const NAME: &str = "read me.txt";
const TARGET: &str = "/read me.txt";

#[tokio::test]
async fn file_conflict_settings_apply_in_both_directions() {
    use crate::preferences::files::Conflict;
    timeout(Duration::from_secs(20), async {
        let dir=tempfile::tempdir().unwrap();
        let server=Fixture::new(&dir,&key()).await;
        server.trust();
        let tree=Tree::new();
        let files=tree.files.clone();
        let (shell,events,session)=server.shell(Terminal::Echo(1),Service::Browse(tree)).await;
        assert!(matches!(events.recv().await.unwrap(),ShellEvent::Ready));
        let file=dir.path().join(NAME);
        fs::write(&file,b"mine").unwrap();
        for direction in [Direction::Upload,Direction::Download] {
            for conflict in [Conflict::Skip,Conflict::Rename] {
                let (updates,_keep)=shell.transfer(Batch{
                    conflict,
                    ..batch(direction,dir.path(),&[NAME])
                }).unwrap();
                if conflict==Conflict::Rename {
                    assert!(matches!(updates.recv().await.unwrap(),TransferEvent::Renamed{index:0,path} if path=="read me (1).txt"));
                    check_results(updates,&[Ok(if direction==Direction::Upload {4}else{13})]).await;
                } else {
                    check_results(updates,&[Err(TransferError::Exists)]).await;
                }
                assert_eq!(fs::read(&file).unwrap(),b"mine");
                assert_eq!(files.lock().unwrap()[TARGET],b"hello, world!");
            }
        }
        assert_eq!(fs::read(dir.path().join("read me (1).txt")).unwrap(),b"hello, world!");
        assert_eq!(files.lock().unwrap()["/read me (1).txt"],b"mine");
        for direction in [Direction::Upload,Direction::Download] {
            fs::write(&file,if direction==Direction::Upload {b"mine"} else {b"test"}).unwrap();
            let (updates,_keep)=shell.transfer(Batch{
                conflict:Conflict::Overwrite,
                ..batch(direction,dir.path(),&[NAME])
            }).unwrap();
            check_results(updates,&[Ok(4)]).await;
            assert_eq!(fs::read(&file).unwrap(),b"mine");
            assert_eq!(files.lock().unwrap()[TARGET],b"mine");
        }
        drop(shell);
        let _=session.await;
    }).await.expect("file policy stalled for a decision");
}

#[tokio::test]
async fn text_edit_uses_a_fixed_private_filename_and_confirms_upload() {
    timeout(Duration::from_secs(20), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let tree = Tree::new();
        let files = tree.files.clone();
        let (shell, events, session) = server.shell(Terminal::Echo(1), Service::Browse(tree)).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        let request = |direction| Batch {
            document: true,
            ..batch(direction, dir.path(), &[NAME])
        };
        let (updates, _keep) = shell.transfer(request(Direction::Download)).unwrap();
        check_results(updates, &[Ok(13)]).await;
        assert!(!dir.path().join(NAME).exists());
        let file = dir.path().join(Batch::DOCUMENT);
        assert_eq!(fs::read(&file).unwrap(), b"hello, world!");
        fs::write(&file, b"edited").unwrap();
        let (updates, _keep) = shell.transfer(request(Direction::Upload)).unwrap();
        conflict(&updates).await.send(true).await.unwrap();
        check_results(updates, &[Ok(6)]).await;
        assert_eq!(files.lock().unwrap()[TARGET], b"edited");
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("editing a temporary copy stalled");
}

#[tokio::test]
async fn cancelled_overwrites_keep_the_original_and_require_new_consent() {
    timeout(Duration::from_secs(30), async {
        let config = tempfile::tempdir().unwrap();
        let server = Fixture::new(&config, &key()).await;
        server.trust();
        for direction in [Direction::Upload, Direction::Download] {
            let dir = tempfile::tempdir().unwrap();
            let local = dir.path().join(NAME);
            let source = vec![42; 83_000];
            let (started, copying) = oneshot::channel();
            let (resume, paused) = oneshot::channel();
            let mut tree = Tree::new();
            let files = tree.files.clone();
            let upload = direction == Direction::Upload;
            if upload {
                tree.write_pause = Some((started, paused));
                fs::write(&local, &source).unwrap();
            } else {
                tree.read_pause = Some((started, paused));
                files.lock().unwrap().insert(TARGET.into(), source.clone());
                fs::write(&local, b"local original").unwrap();
            }
            let (shell, events, session) =
                server.shell(Terminal::Echo(1), Service::Browse(tree)).await;
            assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
            expect_output(&events, "SESSION-1\r\nSIZE-80x25\r\n").await;
            let transfer = || {
                shell
                    .transfer(batch(direction, dir.path(), &[NAME]))
                    .unwrap()
            };
            let (updates, cancel) = transfer();
            let reply = conflict(&updates).await;
            shell.write(b"waiting for consent");
            expect_output(&events, "waiting for consent").await;
            assert_eq!(files.lock().unwrap().len(), 2);
            assert_eq!(dir.path().read_dir().unwrap().count(), 1);
            reply.send(true).await.unwrap();
            copying.await.unwrap();
            if upload {
                let tree = files.lock().unwrap();
                assert_eq!(tree[TARGET], b"hello, world!");
                assert!(
                    tree.iter()
                        .any(|(name, bytes)| name.ends_with(".part") && !bytes.is_empty())
                );
            } else {
                assert_eq!(fs::read(&local).unwrap(), b"local original");
                assert_eq!(dir.path().read_dir().unwrap().count(), 2);
            }
            cancel.send(()).await.unwrap();
            resume.send(()).unwrap();
            check_results(updates, &[Err(TransferError::Cancelled)]).await;
            assert_eq!(files.lock().unwrap().len(), 2);
            assert_eq!(dir.path().read_dir().unwrap().count(), 1);
            if upload {
                assert_eq!(files.lock().unwrap()[TARGET], b"hello, world!");
            } else {
                assert_eq!(fs::read(&local).unwrap(), b"local original");
            }
            let (updates, _keep) = transfer();
            conflict(&updates).await.send(true).await.unwrap();
            check_results(updates, &[Ok(source.len() as u64)]).await;
            assert_eq!(files.lock().unwrap()[TARGET], source);
            assert_eq!(fs::read(&local).unwrap(), source);
            drop(shell);
            let _ = session.await;
        }
    })
    .await
    .expect("overwrite conflict blocked the transfer or SSH shell");
}

#[tokio::test]
async fn transport_loss_before_commit_cannot_replace_the_original() {
    timeout(Duration::from_secs(20), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let (started, writing) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        let tree = Tree {
            write_pause: Some((started, paused)),
            ..Tree::new()
        };
        let files = tree.files.clone();
        let (shell, events, session) = server.shell(Terminal::Echo(1), Service::Browse(tree)).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-1\r\nSIZE-80x25\r\n").await;
        fs::write(dir.path().join(NAME), vec![5; 75_000]).unwrap();
        let (updates, _keep) = shell
            .transfer(batch(Direction::Upload, dir.path(), &[NAME]))
            .unwrap();
        conflict(&updates).await.send(true).await.unwrap();
        writing.await.unwrap();
        // Echo(1) aborts the underlying TCP session on Ctrl+D.
        shell.write(&[4]);
        assert!(matches!(session.await, Err(russh::Error::Disconnect)));
        let _ = resume.send(());
        assert!(matches!(
            events.recv().await.unwrap(),
            ShellEvent::Closed(ShellEnd::Disconnected)
        ));
        while let Ok(event) = updates.recv().await {
            assert!(matches!(
                event,
                TransferEvent::Progress { .. }
                    | TransferEvent::Finished {
                        result: Err(TransferError::Disconnected),
                        ..
                    }
            ));
        }
        assert_eq!(files.lock().unwrap()[TARGET], b"hello, world!");
    })
    .await
    .expect("transfer survived a disconnected shell");
}

#[tokio::test]
async fn unsafe_replacements_fail_without_blocking_the_next_file() {
    timeout(Duration::from_secs(20), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        fs::write(dir.path().join(NAME), b"upload").unwrap();
        fs::write(dir.path().join("next"), b"ok").unwrap();
        for rename in [Rename::NoExtension, Rename::Normal] {
            let tree = Tree {
                rename,
                ..Tree::new()
            };
            let files = tree.files.clone();
            let (shell, events, session) =
                server.shell(Terminal::Echo(1), Service::Browse(tree)).await;
            assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
            let (updates, _keep) = shell
                .transfer(batch(Direction::Upload, dir.path(), &[NAME, "next"]))
                .unwrap();
            let (error, expected) = if rename == Rename::NoExtension {
                (TransferError::Unsupported, b"hello, world!".as_slice())
            } else {
                let reply = conflict(&updates).await;
                files
                    .lock()
                    .unwrap()
                    .insert(TARGET.into(), b"changed".to_vec());
                reply.send(true).await.unwrap();
                (TransferError::Changed, b"changed".as_slice())
            };
            check_results(updates, &[Err(error), Ok(2)]).await;
            assert_eq!(files.lock().unwrap()[TARGET], expected);
            assert_eq!(files.lock().unwrap()["/next"], b"ok");
            assert_eq!(files.lock().unwrap().len(), 3);
            drop(shell);
            let _ = session.await;
        }
    })
    .await
    .expect("failed item stalled the queue");
}

async fn check_verification(updates: Receiver<TransferEvent>, expected: Result<(), TransferError>) {
    assert!(matches!(
        updates.recv().await.unwrap(),
        TransferEvent::Verifying { index: 0 }
    ));
    let TransferEvent::Finished { index: 0, result } = updates.recv().await.unwrap() else {
        panic!("verification must not ask to overwrite, copy, or commit again")
    };
    assert_eq!(result, expected);
    assert!(updates.recv().await.is_err());
}

#[tokio::test]
async fn cancelling_a_prompt_or_changing_the_local_target_preserves_it() {
    timeout(Duration::from_secs(20), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let (shell, events, session) = server
            .shell(Terminal::Echo(1), Service::Browse(Tree::new()))
            .await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        let local = dir.path().join(NAME);
        fs::write(&local, b"original").unwrap();
        let download = || batch(Direction::Download, dir.path(), &[NAME]);
        let (updates, cancel) = shell.transfer(download()).unwrap();
        let stale_prompt = conflict(&updates).await;
        cancel.send(()).await.unwrap();
        check_results(updates, &[Err(TransferError::Cancelled)]).await;
        assert!(stale_prompt.try_send(true).is_err());
        assert_eq!(fs::read(&local).unwrap(), b"original");

        let (updates, _keep) = shell.transfer(download()).unwrap();
        let decision = conflict(&updates).await;
        fs::write(&local, b"edited while waiting").unwrap();
        decision.send(true).await.unwrap();
        loop {
            match updates.recv().await.unwrap() {
                TransferEvent::Progress { .. } | TransferEvent::Committing { .. } => {}
                TransferEvent::Finished { result, .. } => {
                    assert_eq!(result, Err(TransferError::Changed));
                    break;
                }
                other => panic!("unexpected event {other:?}"),
            }
        }
        assert_eq!(fs::read(&local).unwrap(), b"edited while waiting");
        let verify = || Batch {
            verify: Some(Sha256::digest(b"hello, world!").into()),
            ..download()
        };
        let (updates, _keep) = shell.transfer(verify()).unwrap();
        check_verification(updates, Err(TransferError::Uncertain)).await;
        assert_eq!(fs::read(&local).unwrap(), b"edited while waiting");
        fs::write(&local, b"hello, world!").unwrap();
        let (updates, _keep) = shell.transfer(verify()).unwrap();
        check_verification(updates, Ok(())).await;
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("a prompt or check stalled the download");
}

#[tokio::test]
async fn lost_rename_reply_checks_the_original_bytes_without_replaying_the_write() {
    timeout(Duration::from_secs(30), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let source = vec![0x55; 66_000];
        let expected: [u8; 32] = Sha256::digest(&source).into();
        for rename in [Rename::LostReply, Rename::LostReplyAndChanged] {
            let tree = Tree {
                rename,
                ..Tree::new()
            };
            let files = tree.files.clone();
            let (shell, events, session) =
                server.shell(Terminal::Echo(1), Service::Browse(tree)).await;
            assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
            fs::write(dir.path().join(NAME), &source).unwrap();
            let upload = || batch(Direction::Upload, dir.path(), &[NAME]);
            let (updates, _keep) = shell.transfer(upload()).unwrap();
            conflict(&updates).await.send(true).await.unwrap();
            let digest = loop {
                match updates.recv().await.unwrap() {
                    TransferEvent::Progress { index: 0, .. } => {}
                    TransferEvent::Committing { index: 0, digest } => break digest,
                    event => panic!("missing commit proof, got {event:?}"),
                }
            };
            assert_eq!(digest, expected);
            if rename == Rename::LostReply {
                check_verification(updates, Ok(())).await;
                assert_eq!(files.lock().unwrap()[TARGET], source);
            } else {
                check_verification(updates, Err(TransferError::Uncertain)).await;
                let observed = files.lock().unwrap()[TARGET].clone();
                assert_eq!(observed.len(), source.len());
                assert_ne!(observed, source);
                // Rechecking must use the original digest, not today's local source.
                fs::write(dir.path().join(NAME), &observed).unwrap();
                let recheck = || {
                    shell
                        .transfer(Batch {
                            verify: Some(digest),
                            ..upload()
                        })
                        .unwrap()
                };
                let (updates, _keep) = recheck();
                check_verification(updates, Err(TransferError::Uncertain)).await;
                assert_eq!(files.lock().unwrap()[TARGET], observed);
                files.lock().unwrap().insert(TARGET.into(), source.clone());
                let (updates, _keep) = recheck();
                check_verification(updates, Ok(())).await;
                assert_eq!(files.lock().unwrap()[TARGET], source);
            }
            assert_eq!(files.lock().unwrap().len(), 2);
            drop(shell);
            let _ = session.await;
        }
    })
    .await
    .expect("lost receipt left a transfer hanging");
}
