//! One DCC transfer's task, from the connection to the last byte.

use super::*;

/// One transfer, from opening the connection to the last byte.
///
/// Everything it learns goes back to the session as a command — the port it
/// opened, how far it has got, how it ended — so the session hears about a
/// transfer the way it hears about anything else. Nothing is decided here.
pub(super) async fn run_transfer(
    job: TransferJob,
    inbox: mpsc::WeakSender<SessionCommand>,
    resumed: watch::Receiver<u64>,
) {
    let (progress, updates) = mpsc::channel(4);
    let forwarding = tokio::spawn(forward_progress(job.id.clone(), inbox.clone(), updates));

    let stream = match connect_transfer(&job, &inbox).await {
        Ok(stream) => stream,
        Err(error) => {
            forwarding.abort();
            report_transfer(&inbox, &job.id, job.from, Some(error.to_string())).await;
            return;
        }
    };

    let moved = match job.incoming {
        true => dcc::receive(stream, &job.path, job.from, job.size, progress).await,
        false => {
            // Read here rather than when the job was made: a resume agreed
            // after the port opened is still agreed before anybody dials it.
            let from = *resumed.borrow();
            dcc::send(stream, &job.path, from, progress).await
        }
    };
    let _ = forwarding.await;

    match moved {
        Ok(at) => report_transfer(&inbox, &job.id, at, None).await,
        Err(error) => {
            let at = reached(&error, job.from);
            report_transfer(&inbox, &job.id, at, Some(error.to_string())).await;
        }
    }
}

pub(super) async fn connect_transfer(
    job: &TransferJob,
    inbox: &mpsc::WeakSender<SessionCommand>,
) -> Result<tokio::net::TcpStream, TransferError> {
    match &job.endpoint {
        TransferEndpoint::Dial { address, port } => dcc::dial(*address, *port).await,
        TransferEndpoint::Listen { ports, advertised } => {
            let waiting = dcc::Waiting::open(*ports, *advertised).await?;
            let port = waiting.port();
            // Before accepting, because the number is what the other side is
            // about to be told to connect to.
            if let Some(inbox) = inbox.upgrade() {
                let listening = SessionCommand::TransferListening {
                    id: job.id.clone(),
                    port,
                };
                let _ = inbox.send(listening).await;
            }
            waiting.accept().await
        }
    }
}

/// How far a failed transfer got, which only the two failures that happen
/// mid-file know. Everything else failed before a byte moved.
pub(super) fn reached(error: &TransferError, from: u64) -> u64 {
    match error {
        TransferError::Interrupted { at, .. } | TransferError::Short { at, .. } => *at,
        _ => from,
    }
}

pub(super) async fn forward_progress(
    id: String,
    inbox: mpsc::WeakSender<SessionCommand>,
    mut updates: mpsc::Receiver<u64>,
) {
    while let Some(at) = updates.recv().await {
        let Some(inbox) = inbox.upgrade() else {
            return;
        };
        let moved = SessionCommand::TransferProgress { id: id.clone(), at };
        if inbox.send(moved).await.is_err() {
            return;
        }
    }
}

pub(super) async fn report_transfer(
    inbox: &mpsc::WeakSender<SessionCommand>,
    id: &str,
    at: u64,
    failure: Option<String>,
) {
    let Some(inbox) = inbox.upgrade() else {
        return;
    };
    let finished = SessionCommand::TransferFinished {
        id: id.to_owned(),
        at,
        failure,
    };
    let _ = inbox.send(finished).await;
}
