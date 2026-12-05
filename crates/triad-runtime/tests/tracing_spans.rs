//! Each command runs in a `triad.command` span whose fields say what happened.

use std::io::Write;
use std::sync::{Arc, Mutex};

use bank::{Account, AccountCommand};
use tracing_subscriber::fmt::format::FmtSpan;
use triad_core::Ctx;
use triad_runtime::{MemoryStore, Runtime};

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn commands_are_traced_with_their_outcome() {
    let buffer = Buffer::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_span_events(FmtSpan::CLOSE)
        .with_ansi(false)
        .finish();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    tracing::subscriber::with_default(subscriber, || {
        runtime.block_on(async {
            let rt = Runtime::new(&bank::app(), MemoryStore::new());
            let id = "acc-traced".to_owned();
            let open = AccountCommand::Open {
                owner: "ada".into(),
                overdraft_limit_cents: 0,
            };
            rt.execute::<Account>(&id, &open, &Ctx::default())
                .await
                .unwrap();
            // Opening twice is a domain error: traced with its code, not logged as a warning.
            assert!(
                rt.execute::<Account>(&id, &open, &Ctx::default())
                    .await
                    .is_err()
            );
        });
    });
    let output = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
    assert!(output.contains("triad.command"), "{output}");
    assert!(output.contains("aggregate=\"Account\""), "{output}");
    assert!(output.contains("command=Open"), "{output}");
    assert!(output.contains("outcome=\"ok\""), "{output}");
    assert!(output.contains("version=1"), "{output}");
    assert!(
        output.contains("outcome=\"account.already_open\""),
        "{output}"
    );
    assert!(
        !output.contains("WARN"),
        "domain errors are not warnings: {output}"
    );
}

#[test]
fn a_projection_batch_is_traced_with_its_positions() {
    let buffer = Buffer::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_span_events(FmtSpan::CLOSE)
        .with_ansi(false)
        .finish();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    tracing::subscriber::with_default(subscriber, || {
        runtime.block_on(async {
            use std::sync::Arc;
            use triad_runtime::ProjectionRunner;
            let store = Arc::new(MemoryStore::new());
            let rt = Runtime::new(&bank::app(), Arc::clone(&store));
            let id = "acc-span".to_owned();
            rt.execute::<Account>(
                &id,
                &AccountCommand::Open {
                    owner: "ada".into(),
                    overdraft_limit_cents: 0,
                },
                &Ctx::default(),
            )
            .await
            .unwrap();
            ProjectionRunner::new(&bank::app(), store)
                .catch_up()
                .await
                .unwrap();
        });
    });
    let output = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
    assert!(output.contains("triad.projection"), "{output}");
    assert!(output.contains("projection=\"AccountBalance\""), "{output}");
    assert!(output.contains("version=1"), "{output}");
    assert!(output.contains("from=0"), "{output}");
    assert!(output.contains("to=1"), "{output}");
    assert!(output.contains("applied=1"), "{output}");
    assert!(output.contains("set_aside=0"), "{output}");
    assert!(output.contains("outcome=\"applied\""), "{output}");
}
