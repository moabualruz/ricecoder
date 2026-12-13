use ricecoder_tui::error_handling::{ErrorCategory, ErrorManager, RiceError};
use ricecoder_tui::real_time_updates::*;

fn stream(id: &str, ty: StreamType) -> RealTimeStream {
    RealTimeStream::new(id.into(), ty, "name".into(), "desc".into())
}

#[tokio::test]
async fn new_stream_is_queued_and_active() {
    let s = stream("op1", StreamType::ChatResponse);
    assert!(s.is_active().await);
    let info = s.operation_info().await;
    assert_eq!(info.id, "op1");
    assert_eq!(info.name, "name");
    assert_eq!(info.description, "desc");
    assert_eq!(info.status, OperationStatus::Queued);
    assert_eq!(info.progress, None);
    assert_eq!(info.operation_type, StreamType::ChatResponse);
    assert!(!info.cancellation_token.is_cancelled());
}

#[tokio::test]
async fn send_delivers_to_subscribers() {
    let s = stream("op", StreamType::FileOperation);
    let mut rx = s.subscribe();
    s.send(StreamData::TextToken("hi".into())).await.unwrap();
    match rx.recv().await.unwrap() {
        StreamData::TextToken(t) => assert_eq!(t, "hi"),
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn update_status_and_progress_are_recorded_and_broadcast() {
    let s = stream("op", StreamType::NetworkRequest);
    let mut rx = s.subscribe();
    s.update_status(OperationStatus::Running).await;
    s.update_progress(0.5).await;
    assert_eq!(s.operation_info().await.status, OperationStatus::Running);
    assert_eq!(s.operation_info().await.progress, Some(0.5));
    assert!(matches!(
        rx.recv().await.unwrap(),
        StreamData::StatusUpdate(OperationStatus::Running)
    ));
    match rx.recv().await.unwrap() {
        StreamData::ProgressUpdate(p) => assert_eq!(p, 0.5),
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn progress_is_clamped_in_info() {
    let s = stream("op", StreamType::BackgroundTask);
    s.update_progress(7.0).await;
    assert_eq!(s.operation_info().await.progress, Some(1.0));
    s.update_progress(-3.0).await;
    assert_eq!(s.operation_info().await.progress, Some(0.0));
}

#[tokio::test]
async fn complete_deactivates_and_rejects_further_sends() {
    let s = stream("op", StreamType::SystemMonitor);
    let mut rx = s.subscribe();
    s.complete("done".into()).await;
    assert!(!s.is_active().await);
    assert_eq!(s.operation_info().await.status, OperationStatus::Completed);
    let err = s.send(StreamData::TextToken("x".into())).await.unwrap_err();
    assert_eq!(err.to_string(), "Stream is not active");
    assert!(matches!(
        rx.recv().await.unwrap(),
        StreamData::StatusUpdate(OperationStatus::Completed)
    ));
    match rx.recv().await.unwrap() {
        StreamData::Completion(r) => assert_eq!(r, "done"),
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn fail_marks_failed_and_emits_error() {
    let s = stream("op", StreamType::ChatResponse);
    let mut rx = s.subscribe();
    s.fail(RiceError::new("boom", ErrorCategory::Network)).await;
    assert!(!s.is_active().await);
    assert_eq!(s.operation_info().await.status, OperationStatus::Failed);
    assert!(matches!(
        rx.recv().await.unwrap(),
        StreamData::StatusUpdate(OperationStatus::Failed)
    ));
    match rx.recv().await.unwrap() {
        StreamData::Error(e) => {
            assert_eq!(e.message, "boom");
            assert_eq!(e.category, ErrorCategory::Network);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn cancel_trips_token_and_deactivates() {
    let s = stream("op", StreamType::ChatResponse);
    let token = s.operation_info().await.cancellation_token;
    s.cancel().await;
    assert!(token.is_cancelled());
    assert!(!s.is_active().await);
    assert_eq!(s.operation_info().await.status, OperationStatus::Cancelled);
}

#[tokio::test]
async fn coordinator_create_get_remove() {
    let rt = RealTimeUpdates::new(ErrorManager::new());
    assert!(rt.get_stream("a").await.is_none());
    let s = rt
        .create_stream(
            "a".into(),
            StreamType::FileOperation,
            "n".into(),
            "d".into(),
        )
        .await;
    assert_eq!(s.operation_info().await.id, "a");
    assert!(rt.get_stream("a").await.is_some());
    assert_eq!(rt.active_streams().await.len(), 1);
    rt.remove_stream("a").await;
    assert!(rt.get_stream("a").await.is_none());
    assert!(rt.active_streams().await.is_empty());
}

#[tokio::test]
async fn coordinator_filters_and_cancels_by_type() {
    let rt = RealTimeUpdates::new(ErrorManager::default());
    let a = rt
        .create_stream("a".into(), StreamType::ChatResponse, "n".into(), "d".into())
        .await;
    let b = rt
        .create_stream("b".into(), StreamType::ChatResponse, "n".into(), "d".into())
        .await;
    let c = rt
        .create_stream(
            "c".into(),
            StreamType::FileOperation,
            "n".into(),
            "d".into(),
        )
        .await;
    assert_eq!(rt.streams_by_type(StreamType::ChatResponse).await.len(), 2);
    assert_eq!(rt.streams_by_type(StreamType::SystemMonitor).await.len(), 0);
    rt.cancel_by_type(StreamType::ChatResponse).await;
    assert!(!a.is_active().await);
    assert!(!b.is_active().await);
    assert!(c.is_active().await);
}

#[tokio::test]
async fn statistics_count_status_and_type() {
    let rt = RealTimeUpdates::new(ErrorManager::new());
    let types = [
        StreamType::ChatResponse,
        StreamType::FileOperation,
        StreamType::NetworkRequest,
        StreamType::BackgroundTask,
        StreamType::SystemMonitor,
        StreamType::ChatResponse,
    ];
    let statuses = [
        OperationStatus::Queued,
        OperationStatus::Running,
        OperationStatus::Paused,
        OperationStatus::Completed,
        OperationStatus::Failed,
        OperationStatus::Cancelled,
    ];
    for (i, (ty, st)) in types.iter().zip(statuses).enumerate() {
        let s = rt
            .create_stream(format!("s{i}"), *ty, "n".into(), "d".into())
            .await;
        s.update_status(st).await;
    }
    let stats = rt.get_statistics().await;
    assert_eq!(stats.total_operations, 6);
    assert_eq!(stats.queued_operations, 1);
    assert_eq!(stats.running_operations, 1);
    assert_eq!(stats.paused_operations, 1);
    assert_eq!(stats.completed_operations, 1);
    assert_eq!(stats.failed_operations, 1);
    assert_eq!(stats.cancelled_operations, 1);
    assert_eq!(stats.chat_operations, 2);
    assert_eq!(stats.file_operations, 1);
    assert_eq!(stats.network_operations, 1);
    assert_eq!(stats.background_operations, 1);
    assert_eq!(stats.system_operations, 1);
}

#[tokio::test]
async fn global_receiver_is_independent_subscription() {
    let rt = RealTimeUpdates::new(ErrorManager::new());
    let mut rx = rt.global_receiver();
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn progress_indicator_tracks_stream_data() {
    let mut p = ProgressIndicator::new("op".into());
    assert_eq!(p.progress().await, None);
    assert_eq!(p.status().await, OperationStatus::Queued);
    assert_eq!(p.status_text().await, "Queued");
    assert_eq!(p.progress_bar(4).await, "[░░░░] 0.0%");

    p.update_from_stream(&StreamData::ProgressUpdate(0.5)).await;
    p.update_from_stream(&StreamData::StatusUpdate(OperationStatus::Running))
        .await;
    p.update_from_stream(&StreamData::TextToken("ignored".into()))
        .await;
    assert_eq!(p.progress().await, Some(0.5));
    assert_eq!(p.status().await, OperationStatus::Running);
    assert_eq!(p.status_text().await, "Running");
    assert_eq!(p.progress_bar(10).await, "[█████░░░░░] 50.0%");

    let s = std::sync::Arc::new(stream("op", StreamType::ChatResponse));
    p.attach_stream(s);
}

#[tokio::test]
async fn progress_indicator_status_text_covers_all_states() {
    let p = ProgressIndicator::new("op".into());
    for (st, text) in [
        (OperationStatus::Paused, "Paused"),
        (OperationStatus::Completed, "Completed"),
        (OperationStatus::Failed, "Failed"),
        (OperationStatus::Cancelled, "Cancelled"),
    ] {
        p.update_from_stream(&StreamData::StatusUpdate(st)).await;
        assert_eq!(p.status_text().await, text);
    }
}

#[tokio::test]
async fn progress_broadcast_is_clamped() {
    let s = stream("op", StreamType::BackgroundTask);
    let mut rx = s.subscribe();
    s.update_progress(7.0).await;
    s.update_progress(-3.0).await;
    match rx.recv().await.unwrap() {
        StreamData::ProgressUpdate(p) => assert_eq!(p, 1.0),
        other => panic!("unexpected {other:?}"),
    }
    match rx.recv().await.unwrap() {
        StreamData::ProgressUpdate(p) => assert_eq!(p, 0.0),
        other => panic!("unexpected {other:?}"),
    }
}
