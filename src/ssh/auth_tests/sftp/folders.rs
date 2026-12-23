//! Recursive transfers over the same SSH and SFTP sessions as the desktop.
use super::*;
use std::{fs, path::Path};
use transfers::{batch, check_results};

const ROOT: &str = "中文 目录";
const FILES: [(&str, &[u8]); 5] = [
    ("甲/同名.txt", b"left\0\xff"),
    ("乙/同名.txt", "不同的内容".as_bytes()),
    ("乙/空文件", b""),
    ("乙/retry-upload.bin", b"retry upload"),
    ("乙/retry-download.bin", b"retry download"),
];

fn folder(direction: Direction, local: &Path) -> Batch {
    Batch {
        folders: vec![0],
        ..batch(direction, local, &[ROOT])
    }
}

fn retry(direction: Direction, local: &Path, leaf: &str) -> Batch {
    Batch {
        parents: vec![ROOT.into(), "乙".into()],
        ..batch(direction, local, &[leaf])
    }
}

type Report = BTreeMap<String, (bool, Result<(), TransferError>)>;

async fn report(updates: Receiver<TransferEvent>) -> Report {
    let mut entries = vec![(ROOT.to_owned(), true)];
    let mut results = Report::new();
    while let Ok(event) = updates.recv().await {
        match event {
            TransferEvent::Discovered {
                index,
                path,
                directory,
            } => {
                assert_eq!(index, entries.len(), "new rows must append");
                entries.push((path, directory));
            }
            TransferEvent::Progress { index, .. } | TransferEvent::Committing { index, .. } => {
                let (path, directory) = &entries[index];
                assert!(!*directory && !results.contains_key(path));
            }
            TransferEvent::Finished { index, result } => {
                let (path, directory) = &entries[index];
                assert!(
                    results.insert(path.clone(), (*directory, result)).is_none(),
                    "{path}"
                );
            }
            other => panic!("unexpected event in recursive copy: {other:?}"),
        }
    }
    assert_eq!(
        results.len(),
        entries.len(),
        "each row needs one final result"
    );
    results
}

fn check_tree(mut results: Report, failed: &str, download: bool) {
    for path in ["", "/甲", "/乙", "/乙/空目录"] {
        assert_eq!(
            results.remove(&format!("{ROOT}{path}")),
            Some((true, Ok(()))),
            "{path}"
        );
    }
    for (path, _) in FILES {
        let expected = if path == failed {
            Err(TransferError::PermissionDenied)
        } else {
            Ok(())
        };
        assert_eq!(
            results.remove(&format!("{ROOT}/{path}")),
            Some((false, expected)),
            "{path}"
        );
    }
    if download {
        assert_eq!(
            results.remove("中文 目录/测试 文件.txt"),
            Some((false, Ok(())))
        );
        assert_eq!(
            results.remove("中文 目录/乙/shortcut"),
            Some((false, Err(TransferError::Skipped)))
        );
    }
    assert!(results.is_empty(), "unexpected paths: {results:?}");
}

#[tokio::test]
async fn recursive_merge_keeps_paths_and_retries_only_failed_leaves_in_both_directions() {
    timeout(Duration::from_secs(30), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let (started, reading) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        let tree = Tree {
            pause: Some((started, paused)),
            ..Tree::new()
        };
        let files = tree.files.clone();
        let nodes = tree.nodes.clone();
        let (shell, events, session) = server.shell(Terminal::Echo(1), Service::Browse(tree)).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-1\r\nSIZE-80x25\r\n").await;

        let source = dir.path().join(ROOT);
        fs::create_dir_all(source.join("甲")).unwrap();
        fs::create_dir_all(source.join("乙/空目录")).unwrap();
        for (path, bytes) in FILES {
            fs::write(source.join(path), bytes).unwrap();
        }
        let (updates, _upload) = shell
            .transfer(folder(Direction::Upload, dir.path()))
            .unwrap();
        check_tree(report(updates).await, "乙/retry-upload.bin", false);
        {
            let remote = files.lock().unwrap();
            assert_eq!(remote["/中文 目录/测试 文件.txt"], vec![b'x'; 42]);
            assert!(!remote.contains_key("/中文 目录/乙/retry-upload.bin"));
            assert!(!remote.keys().any(|path| path.ends_with(".part")));
        }
        assert!(
            nodes
                .lock()
                .unwrap()
                .directories
                .contains("/中文 目录/乙/空目录")
        );

        // Even a retry must recheck all parents before opening the source or destination.
        let upload = || retry(Direction::Upload, dir.path(), "retry-upload.bin");
        {
            let mut state = nodes.lock().unwrap();
            state.directories.remove("/中文 目录/乙");
            state.links.insert("/中文 目录/乙".into());
        }
        let (updates, _blocked) = shell.transfer(upload()).unwrap();
        check_results(updates, &[Err(TransferError::NotDirectory)]).await;
        {
            let mut state = nodes.lock().unwrap();
            state.links.remove("/中文 目录/乙");
            state.directories.insert("/中文 目录/乙".into());
            state.links.insert("/中文 目录/乙/shortcut".into());
        }
        let (updates, _retry) = shell.transfer(upload()).unwrap();
        check_results(updates, &[Ok(b"retry upload".len() as u64)]).await;
        {
            let remote = files.lock().unwrap();
            assert_eq!(remote.len(), FILES.len() + 2);
            for (path, bytes) in FILES {
                assert_eq!(remote[&format!("/{ROOT}/{path}")], bytes, "{path}");
            }
        }

        let dest = tempfile::tempdir().unwrap();
        let target = dest.path().join(ROOT);
        fs::create_dir_all(target.join("乙")).unwrap();
        fs::write(target.join("乙/keep"), b"local original").unwrap();
        let (updates, _download) = shell
            .transfer(folder(Direction::Download, dest.path()))
            .unwrap();
        // Queue a second OPENDIR on the same path before the first READDIR returns.
        reading.await.unwrap();
        let browser = shell.list(format!("/{ROOT}")).unwrap();
        shell.write(b"concurrent");
        expect_output(&events, "concurrent").await;
        resume.send(()).unwrap();
        let listing = browser.recv().await.unwrap().unwrap();
        let names: Vec<_> = listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["乙", "甲", "测试 文件.txt"]);
        check_tree(report(updates).await, "乙/retry-download.bin", true);
        assert!(target.join("乙/空目录").is_dir());
        assert!(!target.join("乙/retry-download.bin").exists());
        assert!(target.join("乙/shortcut").symlink_metadata().is_err());
        assert_eq!(fs::read(target.join("乙/keep")).unwrap(), b"local original");
        assert_eq!(
            fs::read(target.join("测试 文件.txt")).unwrap(),
            vec![b'x'; 42]
        );

        let download = retry(Direction::Download, dest.path(), "retry-download.bin");
        let (updates, _retry) = shell.transfer(download).unwrap();
        check_results(updates, &[Ok(b"retry download".len() as u64)]).await;
        for (path, _) in FILES {
            assert_eq!(
                fs::read(target.join(path)).unwrap(),
                fs::read(source.join(path)).unwrap(),
                "{path}"
            );
        }
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("recursive upload, browsing, download or selective retry stalled");
}

#[tokio::test]
async fn cancelling_a_nested_conflict_keeps_the_original_and_skips_queued_siblings() {
    timeout(Duration::from_secs(15), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let tree = Tree::new();
        let files = tree.files.clone();
        let (shell, events, session) = server.shell(Terminal::Echo(2), Service::Browse(tree)).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        let source = dir.path().join(ROOT);
        fs::create_dir(&source).unwrap();
        fs::write(source.join("测试 文件.txt"), b"replacement").unwrap();
        fs::write(source.join("稍后.txt"), b"queued").unwrap();

        let (updates, cancel) = shell
            .transfer(folder(Direction::Upload, dir.path()))
            .unwrap();
        let mut paths = vec![ROOT.to_owned()];
        let mut cancelled = Vec::new();
        let mut decision = None;
        while let Ok(event) = updates.recv().await {
            match event {
                TransferEvent::Discovered {
                    index,
                    path,
                    directory: false,
                } => {
                    assert_eq!(index, paths.len());
                    paths.push(path);
                }
                TransferEvent::Finished {
                    index: 0,
                    result: Ok(()),
                } => {}
                TransferEvent::Conflict { index, reply } => {
                    assert_eq!(paths[index], "中文 目录/测试 文件.txt");
                    decision = Some(reply);
                    cancel.send(()).await.unwrap();
                }
                TransferEvent::Finished {
                    index,
                    result: Err(TransferError::Cancelled),
                } => {
                    cancelled.push(paths[index].clone());
                }
                other => panic!("unexpected recursive cancellation event: {other:?}"),
            }
        }
        assert_eq!(cancelled, ["中文 目录/测试 文件.txt", "中文 目录/稍后.txt"]);
        assert!(decision.unwrap().try_send(true).is_err());
        assert_eq!(files.lock().unwrap().len(), 2);
        assert_eq!(
            files.lock().unwrap()["/中文 目录/测试 文件.txt"],
            vec![b'x'; 42]
        );
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("cancelling a recursive conflict stalled");
}

#[cfg(windows)]
#[tokio::test]
async fn recursive_download_does_not_merge_case_colliding_directories() {
    timeout(Duration::from_secs(15), async {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(ROOT);
        fs::create_dir(&root).unwrap();
        // Windows also supports case-sensitive directories. Check the actual
        // destination before expecting two different names to identify one path.
        fs::create_dir(root.join("CaseProbe")).unwrap();
        if !root.join("caseprobe").try_exists().unwrap() {
            return;
        }

        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let tree = Tree::new();
        tree.nodes
            .lock()
            .unwrap()
            .directories
            .extend(["/中文 目录/Data".to_owned(), "/中文 目录/data".to_owned()]);
        tree.files.lock().unwrap().extend([
            ("/中文 目录/Data/upper.txt".to_owned(), b"upper".to_vec()),
            ("/中文 目录/data/lower.txt".to_owned(), b"lower".to_vec()),
        ]);
        let (shell, events, session) = server.shell(Terminal::Echo(2), Service::Browse(tree)).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));

        let (updates, _keep) = shell
            .transfer(folder(Direction::Download, dir.path()))
            .unwrap();
        let results = report(updates).await;
        assert_eq!(results["中文 目录/Data"], (true, Ok(())));
        assert_eq!(
            results["中文 目录/data"],
            (true, Err(TransferError::NameCollision))
        );
        assert_eq!(results["中文 目录/Data/upper.txt"], (false, Ok(())));
        assert_eq!(fs::read(root.join("Data/upper.txt")).unwrap(), b"upper");
        assert!(!root.join("Data/lower.txt").try_exists().unwrap());
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("case-colliding recursive download stalled");
}

#[tokio::test]
async fn recursive_download_uses_lstat_when_readdir_omits_the_file_type() {
    timeout(Duration::from_secs(15), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let tree = Tree::new();
        tree.nodes
            .lock()
            .unwrap()
            .directories
            .insert("/中文 目录/no-mode".into());
        let data: Vec<_> = (0..70_001).map(|n| n as u8).collect();
        tree.files
            .lock()
            .unwrap()
            .insert("/中文 目录/no-mode/no-mode".into(), data.clone());
        let (shell, events, session) = server.shell(Terminal::Echo(2), Service::Browse(tree)).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));

        let (updates, _keep) = shell
            .transfer(folder(Direction::Download, dir.path()))
            .unwrap();
        let results = report(updates).await;
        assert_eq!(results["中文 目录/no-mode"], (true, Ok(())));
        assert_eq!(results["中文 目录/no-mode/no-mode"], (false, Ok(())));
        assert_eq!(
            fs::read(dir.path().join("中文 目录/no-mode/no-mode")).unwrap(),
            data
        );
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("download of entries without READDIR types stalled");
}

#[tokio::test]
async fn cancelling_a_stalled_scan_allows_immediate_browsing() {
    timeout(Duration::from_secs(10), async {
        let dir = tempfile::tempdir().unwrap();
        let server = Fixture::new(&dir, &key()).await;
        server.trust();
        let (started, reading) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        let service = Service::with_pauses(Some((started, paused)), None);
        let (shell, events, session) = server.shell(Terminal::Echo(1), service).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        let (updates, cancel) = shell
            .transfer(folder(Direction::Download, dir.path()))
            .unwrap();
        reading.await.unwrap();
        cancel.send(()).await.unwrap();
        let results = report(updates).await;
        assert_eq!(results[ROOT], (true, Err(TransferError::Cancelled)));
        assert!(!dir.path().join(ROOT).try_exists().unwrap());
        // Do not let the stalled READDIR complete until a new request succeeds.
        let child = list(&shell, "/中文 目录").await.unwrap();
        assert_eq!(child.entries[0].name, "测试 文件.txt");
        let _ = resume.send(());
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("a cancelled recursive scan blocked the next listing");
}

#[tokio::test]
async fn cancelling_a_nested_write_removes_its_partial_file() {
    timeout(Duration::from_secs(15), async {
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
        let original = files.lock().unwrap().clone();
        let (shell, events, session) = server.shell(Terminal::Echo(2), Service::Browse(tree)).await;
        assert!(matches!(events.recv().await.unwrap(), ShellEvent::Ready));
        expect_output(&events, "SESSION-2\r\nSIZE-80x25\r\n").await;
        let local = dir.path().join("中文 目录/子目录");
        fs::create_dir_all(&local).unwrap();
        fs::write(local.join("大文件.bin"), vec![0x5a; 100_000]).unwrap();

        let (updates, cancel) = shell
            .transfer(folder(Direction::Upload, dir.path()))
            .unwrap();
        writing.await.unwrap();
        {
            let remote = files.lock().unwrap();
            assert!(!remote.contains_key("/中文 目录/子目录/大文件.bin"));
            assert!(remote.iter().any(|(path, bytes)| {
                path.starts_with("/中文 目录/子目录/")
                    && path.ends_with(".part")
                    && (1..100_000).contains(&bytes.len())
            }));
        }
        cancel.send(()).await.unwrap();
        resume.send(()).unwrap();
        let results = report(updates).await;
        assert_eq!(
            results["中文 目录/子目录/大文件.bin"],
            (false, Err(TransferError::Cancelled))
        );
        assert_eq!(
            *files.lock().unwrap(),
            original,
            "staging file was not cleaned up"
        );
        shell.write(b"after cancellation");
        expect_output(&events, "after cancellation").await;
        drop(shell);
        let _ = session.await;
    })
    .await
    .expect("cancelling a nested in-flight upload stalled");
}
