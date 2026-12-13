//! Behavior tests for the message and session data models.

use std::collections::HashMap;

use ricecoder_sessions::models::{
    ApiError, CacheTokens, CompletedTime, FilePart, FilePartSource, LegacyAssistantMetadata,
    LegacyMessage, LegacyMessageMetadata, LegacyMessagePart, LegacyPathMetadata,
    LegacyTimeMetadata, LegacyTokenMetadata, LegacyToolInvocation, LspPosition, LspRange,
    MessagePart, SourceExcerpt, TextExcerpt, TimeRange, TimeStamp, TokenBreakdown, ToolState,
};
use ricecoder_sessions::{
    AgentStatus, BackgroundAgent, CodePart, FileReferencePart, ImagePart, Message, MessageRole,
    Session, SessionContext, SessionMode, SessionStatus, ToolStatus,
};
use serde_json::{json, Value};

fn ctx() -> SessionContext {
    SessionContext::new("anthropic".into(), "claude".into(), SessionMode::Chat)
}

#[test]
fn session_new_starts_active_and_empty() {
    let session = Session::new("demo".into(), ctx());
    assert_eq!(session.name, "demo");
    assert_eq!(session.status, SessionStatus::Active);
    assert!(session.history.is_empty());
    assert!(session.background_agents.is_empty());
    assert_eq!(session.created_at, session.updated_at);
    assert!(uuid_like(&session.id));
}

fn uuid_like(s: &str) -> bool {
    s.len() == 36 && s.matches('-').count() == 4
}

#[test]
fn session_ids_are_unique() {
    let a = Session::new("a".into(), ctx());
    let b = Session::new("b".into(), ctx());
    assert_ne!(a.id, b.id);
}

#[test]
fn context_new_has_no_tenant_and_with_tenant_sets_it() {
    let plain = ctx();
    assert_eq!(plain.tenant_id, None);
    assert!(plain.files.is_empty() && plain.custom.is_empty());
    assert_eq!(plain.project_path, None);

    let tenant =
        SessionContext::with_tenant("p".into(), "m".into(), SessionMode::Code, "acme".into());
    assert_eq!(tenant.tenant_id.as_deref(), Some("acme"));
    assert_eq!(tenant.mode, SessionMode::Code);
    assert_eq!(tenant.provider, "p");
    assert_eq!(tenant.model, "m");
}

#[test]
fn message_new_exposes_content_as_first_text_part() {
    let msg = Message::new(MessageRole::User, "hello".into());
    assert_eq!(msg.role, MessageRole::User);
    assert_eq!(msg.parts.len(), 1);
    assert_eq!(msg.content(), "hello");
    assert_eq!(msg.full_content(), "hello");
}

#[test]
fn message_new_empty_has_empty_content() {
    let msg = Message::new_empty(MessageRole::Assistant);
    assert!(msg.parts.is_empty());
    assert_eq!(msg.content(), "");
    assert_eq!(msg.full_content(), "");
}

#[test]
fn content_skips_non_text_parts_and_returns_first_text() {
    let mut msg = Message::new_empty(MessageRole::Assistant);
    msg.add_reasoning("thinking");
    msg.add_text("first");
    msg.add_text("second");
    assert_eq!(msg.content(), "first");
}

#[test]
fn add_text_links_part_to_message_id() {
    let mut msg = Message::new_empty(MessageRole::User);
    msg.add_text("hi");
    match &msg.parts[0] {
        MessagePart::Text {
            message_id, text, ..
        } => {
            assert_eq!(message_id.as_deref(), Some(msg.id.as_str()));
            assert_eq!(text, "hi");
        }
        other => panic!("unexpected part {other:?}"),
    }
}

#[test]
fn full_content_renders_legacy_parts() {
    let mut msg = Message::new_empty(MessageRole::Assistant);
    msg.add_text("answer");
    msg.add_reasoning("because");
    msg.add_code("rust", "fn main() {}");
    msg.add_error("boom");
    msg.add_tool_invocation("grep", json!({"q": "x"}));
    msg.add_tool_result("grep", json!("found"), ToolStatus::Complete, 12);
    msg.parts
        .push(MessagePart::FileReference(FileReferencePart {
            path: "src/lib.rs".into(),
            size: 10,
            content: None,
            line_range: Some((1, 2)),
        }));
    msg.parts.push(MessagePart::Image(ImagePart {
        path: None,
        data: None,
        mime_type: "image/png".into(),
        width: Some(640),
        height: None,
    }));
    let lines: Vec<String> = msg.full_content().lines().map(str::to_string).collect();
    assert_eq!(lines[0], "answer");
    assert_eq!(lines[1], "\u{1F4AD} because");
    assert_eq!(lines[2], "```rust");
    assert_eq!(lines[3], "fn main() {}");
    assert_eq!(lines[4], "```");
    assert_eq!(lines[5], "\u{274C} boom");
    assert_eq!(lines[6], "\u{1F527} grep({\"q\":\"x\"})");
    assert_eq!(lines[7], "\u{2705} grep: \"found\"");
    assert_eq!(lines[8], "\u{1F4C1} src/lib.rs");
    assert!(lines[9].contains("image/png (640x0)"));
}

fn bare_tool_state() -> ToolState {
    ToolState::Pending {
        input: HashMap::new(),
        raw: String::new(),
    }
}

#[test]
fn full_content_renders_v2_parts() {
    let mut msg = Message::new_empty(MessageRole::Assistant);
    msg.parts.push(MessagePart::Tool {
        id: None,
        session_id: None,
        message_id: None,
        call_id: "c1".into(),
        tool: "bash".into(),
        state: bare_tool_state(),
        metadata: None,
    });
    msg.parts.push(MessagePart::StepStart {
        id: None,
        session_id: None,
        message_id: None,
        snapshot: None,
    });
    msg.parts.push(MessagePart::StepFinish {
        id: None,
        session_id: None,
        message_id: None,
        reason: "stop".into(),
        snapshot: None,
        cost: 0.12345,
        tokens: TokenBreakdown {
            input: 1,
            output: 2,
            reasoning: 3,
            cache: CacheTokens { read: 4, write: 5 },
        },
    });
    msg.parts.push(MessagePart::Snapshot {
        id: None,
        session_id: None,
        message_id: None,
        snapshot: "abc".into(),
    });
    msg.parts.push(MessagePart::Patch {
        id: None,
        session_id: None,
        message_id: None,
        hash: "h1".into(),
        files: vec!["a".into(), "b".into()],
    });
    msg.parts.push(MessagePart::Retry {
        id: None,
        session_id: None,
        message_id: None,
        attempt: 3,
        error: ApiError::MessageOutputLengthError,
        time: TimeStamp { created: 1 },
    });
    msg.parts.push(MessagePart::Agent {
        id: None,
        session_id: None,
        message_id: None,
        name: "planner".into(),
        source: None,
    });
    msg.parts.push(MessagePart::Subtask {
        id: None,
        session_id: None,
        message_id: None,
        prompt: "p".into(),
        description: "do it".into(),
        agent: "worker".into(),
        command: None,
    });
    msg.parts.push(MessagePart::Compaction {
        id: None,
        session_id: None,
        message_id: None,
        auto: true,
    });
    msg.parts.push(MessagePart::File {
        id: None,
        session_id: None,
        message_id: None,
        mime: "text/plain".into(),
        filename: None,
        url: "file:///x".into(),
        source: None,
    });
    msg.parts.push(MessagePart::SourceUrl {
        id: None,
        session_id: None,
        message_id: None,
        source_id: "s".into(),
        url: "https://example.test".into(),
        title: Some("Title".into()),
        provider_metadata: None,
    });
    let out = msg.full_content();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "\u{1F527} Tool c1: bash");
    assert_eq!(lines[1], "\u{1F680} Step start");
    assert_eq!(lines[2], "\u{2705} Step finish: stop (cost: 0.1235)");
    assert_eq!(lines[3], "\u{1F4F8} Snapshot: abc");
    assert_eq!(lines[4], "\u{1F500} Patch h1: 2 file(s)");
    assert_eq!(lines[5], "\u{1F504} Retry attempt 3");
    assert_eq!(lines[6], "\u{1F916} Agent: planner");
    assert_eq!(lines[7], "\u{1F4CB} Subtask (worker) - do it");
    assert_eq!(lines[8], "\u{1F4E6} Compaction (auto: true)");
    assert_eq!(lines[9], "\u{1F4C4} File: unknown (text/plain)");
    assert_eq!(lines[10], "\u{1F517} Source: Title - https://example.test");
}

#[test]
fn full_content_uses_placeholders_for_untitled_source_and_named_file() {
    let mut msg = Message::new_empty(MessageRole::Assistant);
    msg.parts.push(MessagePart::File {
        id: None,
        session_id: None,
        message_id: None,
        mime: "image/png".into(),
        filename: Some("a.png".into()),
        url: "u".into(),
        source: None,
    });
    msg.parts.push(MessagePart::SourceUrl {
        id: None,
        session_id: None,
        message_id: None,
        source_id: "s".into(),
        url: "https://e.test".into(),
        title: None,
        provider_metadata: None,
    });
    let out = msg.full_content();
    assert!(out.contains("File: a.png (image/png)"));
    assert!(out.contains("Source: untitled - https://e.test"));
}

#[test]
fn message_role_display_is_lowercase() {
    assert_eq!(MessageRole::User.to_string(), "user");
    assert_eq!(MessageRole::Assistant.to_string(), "assistant");
    assert_eq!(MessageRole::System.to_string(), "system");
}

#[test]
fn background_agent_new_is_running_without_completion() {
    let agent = BackgroundAgent::new("code_review".into(), Some("review".into()));
    assert_eq!(agent.status, AgentStatus::Running);
    assert_eq!(agent.agent_type, "code_review");
    assert_eq!(agent.task.as_deref(), Some("review"));
    assert!(agent.completed_at.is_none());
}

#[test]
fn message_part_serializes_with_kebab_case_tag_and_camel_ids() {
    let part = MessagePart::Text {
        id: Some("p1".into()),
        session_id: Some("s1".into()),
        message_id: Some("m1".into()),
        text: "t".into(),
        synthetic: None,
        ignored: None,
        time: None,
        metadata: None,
    };
    let v = serde_json::to_value(&part).unwrap();
    assert_eq!(
        v,
        json!({"type": "text", "id": "p1", "sessionID": "s1", "messageID": "m1", "text": "t"})
    );

    let step = MessagePart::StepStart {
        id: None,
        session_id: None,
        message_id: None,
        snapshot: Some("x".into()),
    };
    assert_eq!(
        serde_json::to_value(&step).unwrap(),
        json!({"type": "step-start", "snapshot": "x"})
    );
}

#[test]
fn legacy_variants_keep_their_serde_names() {
    let inv = MessagePart::ToolInvocation(ricecoder_sessions::ToolInvocationPart {
        tool_name: "t".into(),
        parameters: json!({}),
        status: ToolStatus::Running,
        started_at: None,
    });
    let v = serde_json::to_value(&inv).unwrap();
    assert_eq!(v["type"], "tool-invocation");
    let back: MessagePart = serde_json::from_value(v).unwrap();
    assert!(matches!(back, MessagePart::ToolInvocation(p) if p.status == ToolStatus::Running));

    let res = MessagePart::ToolResult(ricecoder_sessions::ToolResultPart {
        tool_name: "t".into(),
        result: json!(1),
        status: ToolStatus::Error,
        duration_ms: 5,
        error: Some("bad".into()),
    });
    assert_eq!(serde_json::to_value(&res).unwrap()["type"], "tool-result");

    let fr = MessagePart::FileReference(FileReferencePart {
        path: "a".into(),
        size: 1,
        content: None,
        line_range: None,
    });
    assert_eq!(serde_json::to_value(&fr).unwrap()["type"], "file-reference");

    let src = MessagePart::SourceUrl {
        id: None,
        session_id: None,
        message_id: None,
        source_id: "s".into(),
        url: "u".into(),
        title: None,
        provider_metadata: None,
    };
    let v = serde_json::to_value(&src).unwrap();
    assert_eq!(v["type"], "source-url");
    assert_eq!(v["sourceID"], "s");

    let code = MessagePart::Code(CodePart {
        language: "rs".into(),
        content: "c".into(),
        filename: None,
        line_numbers: false,
    });
    let back: MessagePart = serde_json::from_value(serde_json::to_value(&code).unwrap()).unwrap();
    assert!(matches!(back, MessagePart::Code(c) if c.language == "rs" && !c.line_numbers));
}

#[test]
fn api_error_uses_wire_names_and_round_trips() {
    let err = ApiError::ApiError {
        message: "rate limited".into(),
        status_code: Some(429),
        is_retryable: true,
        response_headers: None,
        response_body: None,
        metadata: None,
    };
    let v = serde_json::to_value(&err).unwrap();
    assert_eq!(v["name"], "APIError");
    assert_eq!(v["statusCode"], 429);
    assert_eq!(v["isRetryable"], true);
    let back: ApiError = serde_json::from_value(v).unwrap();
    assert!(matches!(
        back,
        ApiError::ApiError {
            status_code: Some(429),
            ..
        }
    ));

    let auth = ApiError::ProviderAuthError {
        provider_id: "openai".into(),
        message: "no key".into(),
    };
    let v = serde_json::to_value(&auth).unwrap();
    assert_eq!(v["name"], "ProviderAuthError");
    assert_eq!(v["providerID"], "openai");

    assert_eq!(
        serde_json::to_value(ApiError::MessageOutputLengthError).unwrap(),
        json!({"name": "MessageOutputLengthError"})
    );
    let aborted: ApiError =
        serde_json::from_value(json!({"name": "MessageAbortedError", "message": "x"})).unwrap();
    assert!(matches!(aborted, ApiError::MessageAbortedError { message } if message == "x"));
    let unknown: ApiError =
        serde_json::from_value(json!({"name": "Unknown", "message": "y"})).unwrap();
    assert!(matches!(unknown, ApiError::Unknown { .. }));
}

#[test]
fn tool_state_is_tagged_by_lowercase_status() {
    let mut input = HashMap::new();
    input.insert("k".to_string(), json!(1));
    let states = vec![
        (
            ToolState::Pending {
                input: input.clone(),
                raw: "{}".into(),
            },
            "pending",
        ),
        (
            ToolState::Running {
                input: input.clone(),
                title: Some("t".into()),
                metadata: None,
                time: TimeRange {
                    start: 1,
                    end: None,
                },
            },
            "running",
        ),
        (
            ToolState::Completed {
                input: input.clone(),
                output: "o".into(),
                title: "t".into(),
                metadata: HashMap::new(),
                time: CompletedTime {
                    start: 1,
                    end: 2,
                    compacted: Some(3),
                },
                attachments: Some(vec![FilePart {
                    mime: "text/plain".into(),
                    filename: None,
                    url: "u".into(),
                    source: Some(FilePartSource::Symbol {
                        path: "p".into(),
                        range: LspRange {
                            start: LspPosition {
                                line: 1,
                                character: 2,
                            },
                            end: LspPosition {
                                line: 3,
                                character: 4,
                            },
                        },
                        name: "n".into(),
                        kind: 12,
                        text: TextExcerpt {
                            value: "v".into(),
                            start: 0,
                            end: 1,
                        },
                    }),
                }]),
            },
            "completed",
        ),
        (
            ToolState::Error {
                input,
                error: "e".into(),
                metadata: None,
                time: TimeRange {
                    start: 1,
                    end: Some(2),
                },
            },
            "error",
        ),
    ];
    for (state, tag) in states {
        let v = serde_json::to_value(&state).unwrap();
        assert_eq!(v["status"], tag);
        let back: ToolState = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), v);
    }
}

#[test]
fn file_part_source_tags_are_lowercase() {
    let src = FilePartSource::File {
        path: "a".into(),
        text: TextExcerpt {
            value: "v".into(),
            start: 0,
            end: 1,
        },
    };
    assert_eq!(serde_json::to_value(&src).unwrap()["type"], "file");
}

fn legacy(parts: Vec<LegacyMessagePart>, role: &str) -> LegacyMessage {
    LegacyMessage {
        id: "legacy-1".into(),
        role: role.into(),
        parts,
        metadata: LegacyMessageMetadata {
            time: LegacyTimeMetadata {
                created: 1_700_000_000_000,
                completed: Some(1_700_000_005_000),
            },
            session_id: "sess".into(),
            tool: None,
            assistant: Some(LegacyAssistantMetadata {
                system: vec![],
                model_id: "m".into(),
                provider_id: "p".into(),
                path: LegacyPathMetadata {
                    cwd: "/".into(),
                    root: "/".into(),
                },
                cost: 0.0,
                tokens: LegacyTokenMetadata {
                    input: 0,
                    output: 0,
                    reasoning: 0,
                    cache: CacheTokens { read: 0, write: 0 },
                },
            }),
        },
    }
}

#[test]
fn legacy_message_with_unknown_role_is_rejected() {
    let err = Message::try_from(legacy(vec![], "robot")).unwrap_err();
    assert_eq!(err, "Invalid role: robot");
}

#[test]
fn legacy_roles_map_to_message_roles() {
    for (name, role) in [
        ("user", MessageRole::User),
        ("assistant", MessageRole::Assistant),
        ("system", MessageRole::System),
    ] {
        let msg = Message::try_from(legacy(vec![], name)).unwrap();
        assert_eq!(msg.role, role);
        assert_eq!(msg.id, "legacy-1");
        assert_eq!(msg.timestamp.timestamp(), 1_700_000_000);
    }
}

#[test]
fn legacy_parts_convert_to_v2_parts_with_ids() {
    let mut args = HashMap::new();
    args.insert("path".to_string(), json!("/tmp"));
    let parts = vec![
        LegacyMessagePart::Text { text: "hi".into() },
        LegacyMessagePart::Reasoning {
            text: "why".into(),
            provider_metadata: None,
        },
        LegacyMessagePart::ToolInvocation {
            tool_invocation: LegacyToolInvocation {
                state: "call".into(),
                tool_call_id: "c1".into(),
                tool_name: "ls".into(),
                args: args.clone(),
                result: None,
            },
        },
        LegacyMessagePart::ToolInvocation {
            tool_invocation: LegacyToolInvocation {
                state: "result".into(),
                tool_call_id: "c2".into(),
                tool_name: "ls".into(),
                args: args.clone(),
                result: Some("out".into()),
            },
        },
        LegacyMessagePart::ToolInvocation {
            tool_invocation: LegacyToolInvocation {
                state: "weird".into(),
                tool_call_id: "c3".into(),
                tool_name: "ls".into(),
                args,
                result: None,
            },
        },
        LegacyMessagePart::SourceUrl {
            source_id: "src".into(),
            url: "https://e.test".into(),
            title: Some("T".into()),
            provider_metadata: None,
        },
        LegacyMessagePart::File {
            media_type: "text/plain".into(),
            filename: Some("f.txt".into()),
            url: "file:///f.txt".into(),
        },
        LegacyMessagePart::StepStart,
    ];
    let msg = Message::try_from(legacy(parts, "assistant")).unwrap();
    assert_eq!(msg.parts.len(), 8);

    match &msg.parts[0] {
        MessagePart::Text {
            session_id,
            message_id,
            text,
            ..
        } => {
            assert_eq!(text, "hi");
            assert_eq!(session_id.as_deref(), Some("sess"));
            assert_eq!(message_id.as_deref(), Some("legacy-1"));
        }
        other => panic!("{other:?}"),
    }
    match &msg.parts[1] {
        MessagePart::Reasoning { time, .. } => {
            let t = time.as_ref().unwrap();
            assert_eq!(t.start, 1_700_000_000_000);
            assert_eq!(t.end, Some(1_700_000_005_000));
        }
        other => panic!("{other:?}"),
    }
    match &msg.parts[2] {
        MessagePart::Tool {
            call_id,
            state: ToolState::Pending { raw, .. },
            ..
        } => {
            assert_eq!(call_id, "c1");
            assert_eq!(
                serde_json::from_str::<Value>(raw).unwrap(),
                json!({"path": "/tmp"})
            );
        }
        other => panic!("{other:?}"),
    }
    match &msg.parts[3] {
        MessagePart::Tool {
            state:
                ToolState::Completed {
                    output,
                    title,
                    time,
                    ..
                },
            ..
        } => {
            assert_eq!(output, "out");
            assert_eq!(title, "ls");
            assert_eq!(time.end, 1_700_000_005_000);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        &msg.parts[4],
        MessagePart::Tool {
            state: ToolState::Pending { .. },
            ..
        }
    ));
    assert!(
        matches!(&msg.parts[5], MessagePart::SourceUrl { source_id, .. } if source_id == "src")
    );
    assert!(matches!(&msg.parts[6], MessagePart::File { mime, .. } if mime == "text/plain"));
    assert!(matches!(&msg.parts[7], MessagePart::StepStart { .. }));
}

#[test]
fn legacy_result_without_completion_time_uses_created_time() {
    let mut message = legacy(
        vec![LegacyMessagePart::ToolInvocation {
            tool_invocation: LegacyToolInvocation {
                state: "result".into(),
                tool_call_id: "c".into(),
                tool_name: "t".into(),
                args: HashMap::new(),
                result: None,
            },
        }],
        "user",
    );
    message.metadata.time.completed = None;
    let msg = Message::try_from(message).unwrap();
    match &msg.parts[0] {
        MessagePart::Tool {
            state: ToolState::Completed { output, time, .. },
            ..
        } => {
            assert_eq!(output, "");
            assert_eq!(time.start, time.end);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn legacy_message_deserializes_from_wire_json() {
    let raw = json!({
        "id": "m",
        "role": "user",
        "parts": [
            {"type": "text", "text": "x"},
            {"type": "step-start"},
            {"type": "file", "mediaType": "a/b", "filename": null, "url": "u"}
        ],
        "metadata": {"time": {"created": 5000, "completed": null}, "sessionID": "s", "tool": null, "assistant": null}
    });
    let legacy: LegacyMessage = serde_json::from_value(raw).unwrap();
    assert_eq!(legacy.parts.len(), 3);
    let msg = Message::try_from(legacy).unwrap();
    assert_eq!(msg.timestamp.timestamp(), 5);
}

#[test]
fn source_excerpt_round_trips() {
    let ex = SourceExcerpt {
        value: "v".into(),
        start: 1,
        end: 2,
    };
    let back: SourceExcerpt = serde_json::from_str(&serde_json::to_string(&ex).unwrap()).unwrap();
    assert_eq!((back.value.as_str(), back.start, back.end), ("v", 1, 2));
}

#[test]
fn session_serde_round_trip_preserves_history() {
    let mut session = Session::new("rt".into(), ctx());
    session
        .history
        .push(Message::new(MessageRole::User, "question".into()));
    session
        .background_agents
        .push(BackgroundAgent::new("x".into(), None));
    let json = serde_json::to_string(&session).unwrap();
    let back: Session = serde_json::from_str(&json).unwrap();
    assert_eq!(back.id, session.id);
    assert_eq!(back.history.len(), 1);
    assert_eq!(back.history[0].content(), "question");
    assert_eq!(back.background_agents.len(), 1);
}
