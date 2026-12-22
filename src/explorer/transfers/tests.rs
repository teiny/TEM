use super::*;

fn queue() -> Transfers {
    Transfers {
        route: Some(Rc::new(Route {
            direction: Direction::Upload,
            local: "原始目录".into(),
            remote: "/remote".into(),
        })),
        items: (0..4)
            .map(|index| Item {
                name: index.to_string(),
                bytes: 0,
                total: Some(10),
                state: State::Waiting,
                digest: None,
            })
            .collect(),
        ..Default::default()
    }
}

fn finished(index: usize, result: Result<(), TransferError>) -> TransferEvent {
    TransferEvent::Finished { index, result }
}

#[test]
fn lost_channel_preserves_completed_rows_and_marks_only_unconfirmed_commits() {
    let mut queue = queue();
    queue.apply(finished(0, Ok(())), None);
    queue.apply(
        TransferEvent::Committing {
            index: 1,
            digest: [9; 32],
        },
        None,
    );
    queue.apply(
        TransferEvent::Progress {
            index: 2,
            bytes: 10,
            total: Some(10),
        },
        None,
    );
    queue.stop();
    queue.stop();
    assert_eq!(queue.items[0].state, State::Finished(Ok(())));
    assert_eq!(
        queue.items[1].state,
        State::Finished(Err(TransferError::Uncertain))
    );
    for item in &queue.items[2..] {
        assert_eq!(
            item.state,
            State::Finished(Err(TransferError::Disconnected))
        );
    }
    assert_eq!((queue.succeeded, queue.finished), (1, 4));
}

#[test]
fn reconnect_drains_pending_acks_and_preserves_an_unacknowledged_retry() {
    let mut queue = queue();
    let (send, events) = async_channel::bounded(4);
    let (cancel, _cancelled) = async_channel::bounded(1);
    queue.cancel = Some(cancel);
    queue.pump = Some(Pump {
        _task: Task::ready(()),
        events,
        single: None,
    });
    send.try_send(finished(0, Ok(()))).unwrap();
    send.try_send(finished(1, Err(TransferError::Timeout)))
        .unwrap();
    queue.stop();
    assert!(send.is_closed());
    assert!(!queue.is_running());
    assert_eq!(queue.items[0].state, State::Finished(Ok(())));
    assert_eq!((queue.succeeded, queue.finished), (1, 4));

    queue.single(1, Recovery::Retry).unwrap();
    let (send, events) = async_channel::bounded(1);
    queue.pump = Some(Pump {
        _task: Task::ready(()),
        events,
        single: Some(1),
    });
    // Even if cancellation was just requested, a commit may already be in flight.
    send.try_send(TransferEvent::Committing {
        index: 0,
        digest: [4; 32],
    })
    .unwrap();
    queue.stop();
    assert!(send.is_closed());
    assert_eq!((queue.succeeded, queue.finished), (1, 4));
    assert_eq!(queue.items[0].state, State::Finished(Ok(())));
    assert_eq!(queue.items[1].recovery(), Some(Recovery::Verify));
    assert_eq!(queue.items[1].digest, Some([4; 32]));
    assert!(queue.single(1, Recovery::Retry).is_none());
}

#[test]
fn conflicts_are_explicit_and_scoped_to_one_prompt() {
    let mut queue = queue();
    let (cancel, _cancelled) = async_channel::bounded(1);
    queue.cancel = Some(cancel);
    let (first, answer) = async_channel::bounded(1);
    queue.apply(
        TransferEvent::Conflict {
            index: 0,
            reply: first.clone(),
        },
        None,
    );
    assert!(queue.expanded);
    assert_eq!(queue.conflict(), Some(0));
    assert!(answer.is_empty());
    queue.decide(&first, false);
    assert!(!answer.try_recv().unwrap());
    queue.apply(finished(0, Err(TransferError::Exists)), None);
    let (second, answer) = async_channel::bounded(1);
    queue.apply(
        TransferEvent::Conflict {
            index: 1,
            reply: second.clone(),
        },
        None,
    );
    queue.decide(&first, true);
    assert!(answer.is_empty());
    assert_eq!(queue.conflict(), Some(1));
    queue.decide(&second, true);
    queue.decide(&second, true);
    assert!(answer.try_recv().unwrap());
    assert!(answer.is_empty());
    assert_eq!(queue.conflict(), None);
    assert!(queue.single(0, Recovery::Retry).is_none());
}

#[test]
fn retry_uses_original_directories_and_updates_only_the_selected_failure() {
    let mut queue = queue();
    queue.apply(finished(0, Ok(())), None);
    queue.apply(finished(1, Err(TransferError::PermissionDenied)), None);
    queue.apply(finished(2, Err(TransferError::Cancelled)), None);
    queue.apply(
        TransferEvent::Committing {
            index: 3,
            digest: [3; 32],
        },
        None,
    );
    queue.apply(finished(3, Err(TransferError::Changed)), None);
    assert!(queue.single(0, Recovery::Retry).is_none());
    assert!(queue.single(2, Recovery::Retry).is_none());
    assert!(queue.single(3, Recovery::Verify).is_none());
    let batch = queue.single(3, Recovery::Retry).unwrap();
    assert_eq!(batch.names, ["3"]);
    assert_eq!(batch.direction, Direction::Upload);
    assert_eq!(batch.local, PathBuf::from("原始目录"));
    assert_eq!(batch.remote, "/remote");
    assert_eq!(batch.verify, None);
    assert_eq!((queue.succeeded, queue.finished), (1, 3));
    queue.apply(
        TransferEvent::Progress {
            index: 0,
            bytes: 4,
            total: Some(7),
        },
        Some(3),
    );
    assert_eq!(queue.items[3].bytes, 4);
    assert_eq!(queue.items[0].bytes, 0);
    queue.apply(finished(0, Ok(())), Some(3));
    assert_eq!((queue.succeeded, queue.finished), (2, 4));
    assert_eq!(queue.items[3].state, State::Finished(Ok(())));
    assert_eq!(
        queue.items[1].state,
        State::Finished(Err(TransferError::PermissionDenied))
    );
}

#[test]
fn uncertain_commits_allow_only_read_only_checks_even_after_another_disconnect() {
    let mut queue = queue();
    queue.apply(
        TransferEvent::Committing {
            index: 1,
            digest: [9; 32],
        },
        None,
    );
    queue.apply(TransferEvent::Verifying { index: 1 }, None);
    queue.stop();
    assert!(queue.single(1, Recovery::Retry).is_none());
    let check = queue.single(1, Recovery::Verify).unwrap();
    assert_eq!(check.names, ["1"]);
    assert_eq!(check.verify, Some([9; 32]));
    queue.apply(finished(0, Err(TransferError::Disconnected)), Some(1));
    assert!(queue.single(1, Recovery::Retry).is_none());
    let check = queue.single(1, Recovery::Verify).unwrap();
    assert_eq!(check.verify, Some([9; 32]));
    queue.apply(finished(0, Ok(())), Some(1));
    assert!(queue.single(1, Recovery::Verify).is_none());
    assert_eq!((queue.succeeded, queue.finished), (1, 4));
}
