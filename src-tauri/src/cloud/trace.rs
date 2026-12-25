//! Where a request to an outside service spent its time, and where it stopped.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::Instant;
use windows_sys::Win32::Networking::WinHttp::{
    WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER, WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER,
    WINHTTP_CALLBACK_STATUS_DETECTING_PROXY, WINHTTP_CALLBACK_STATUS_NAME_RESOLVED,
    WINHTTP_CALLBACK_STATUS_REQUEST_SENT, WINHTTP_CALLBACK_STATUS_RESOLVING_NAME,
    WINHTTP_CALLBACK_STATUS_SENDING_REQUEST,
};

/// The steps of one HTTPS request, as the diagnostics name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Opening WinHTTP and the request (no network yet).
    Open,
    /// Proxy detection, name lookup, connecting, TLS and the upload (WinHttpSendRequest).
    Send,
    /// Waiting for the service to start answering (WinHttpReceiveResponse).
    Wait,
    /// Reading the answer.
    Read,
}

/// One cloud recognition request, for the diagnostics: the model, how long each step took
/// and where it failed. Times, status and WinHTTP error numbers only, never the audio,
/// the text or the key. A stalled request took 65 s for 7 s of speech with nothing to say
/// where (2026-12-09); this tells the steps apart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(default)]
pub struct CloudTrace {
    pub model: String,
    pub send_ms: Option<u64>,
    pub wait_ms: Option<u64>,
    pub read_ms: Option<u64>,
    /// Opening WinHTTP and the request, before the send step.
    pub open_ms: Option<u64>,
    /// Inside the send step: when each part began or ended, in ms from its start
    /// (WinHTTP's status notifications). The last one seen says where a stalled send was.
    pub marks: SendMarks,
    /// The HTTP status of the answer.
    pub status: Option<u32>,
    /// The step that failed, or was still running when the app stopped waiting.
    pub stopped_in: Option<Step>,
    /// WinHTTP's error number for that failure (12002: timed out, 12007: name not found,
    /// 12029: could not connect, 12030: connection lost...).
    pub error_code: Option<u32>,
    /// The app stopped waiting before the request ended (it was too slow).
    pub abandoned: bool,
    #[serde(skip)]
    current: Option<(Step, Instant)>,
}

/// Points in the send step, in ms from its start (None: not reached or not reported).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(default)]
pub struct SendMarks {
    /// Looking for a proxy (automatic proxy detection).
    pub proxy_ms: Option<u64>,
    pub resolving_ms: Option<u64>,
    pub resolved_ms: Option<u64>,
    pub connecting_ms: Option<u64>,
    /// Connected (TCP); the TLS handshake follows, then the request is sent.
    pub connected_ms: Option<u64>,
    pub sending_ms: Option<u64>,
    pub sent_ms: Option<u64>,
}

impl SendMarks {
    /// Keeps the first time each point is reported.
    pub(super) fn note(&mut self, status: u32, ms: u64) {
        let slot = match status {
            WINHTTP_CALLBACK_STATUS_DETECTING_PROXY => &mut self.proxy_ms,
            WINHTTP_CALLBACK_STATUS_RESOLVING_NAME => &mut self.resolving_ms,
            WINHTTP_CALLBACK_STATUS_NAME_RESOLVED => &mut self.resolved_ms,
            WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER => &mut self.connecting_ms,
            WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER => &mut self.connected_ms,
            WINHTTP_CALLBACK_STATUS_SENDING_REQUEST => &mut self.sending_ms,
            WINHTTP_CALLBACK_STATUS_REQUEST_SENT => &mut self.sent_ms,
            _ => return,
        };
        slot.get_or_insert(ms);
    }
}

impl CloudTrace {
    /// A request to `model` that has not begun.
    pub(super) fn of(model: &str) -> Self {
        Self {
            model: model.to_owned(),
            ..Self::default()
        }
    }

    fn begin(&mut self, step: Step) {
        self.current = Some((step, Instant::now()));
    }

    /// The running step took this long (also for one still running when abandoned).
    pub(super) fn end(&mut self) {
        if let Some((step, started)) = self.current.take() {
            let ms = Some(started.elapsed().as_millis() as u64);
            match step {
                Step::Open => self.open_ms = ms,
                Step::Send => self.send_ms = ms,
                Step::Wait => self.wait_ms = ms,
                Step::Read => self.read_ms = ms,
            }
        }
    }

    pub(super) fn failed(&mut self, code: u32) {
        self.stopped_in = self.current.map(|(step, _)| step);
        self.error_code = (code != 0).then_some(code);
        self.end();
    }

    /// The app stopped waiting: record the step it was still in and how long so far.
    pub fn abandon(&mut self) {
        if self.current.is_some() {
            self.stopped_in = self.current.map(|(step, _)| step);
            self.end();
            self.abandoned = true;
        }
    }
}

/// Records the steps into a trace, if there is one.
pub(super) struct Tracker<'a>(pub(super) Option<&'a Mutex<CloudTrace>>);

impl Tracker<'_> {
    pub(super) fn with(&self, change: impl FnOnce(&mut CloudTrace)) {
        if let Some(trace) = self.0 {
            if let Ok(mut trace) = trace.lock() {
                change(&mut trace);
            }
        }
    }

    pub(super) fn step(&self, step: Step) {
        self.with(|trace| {
            trace.end();
            trace.begin(step);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trace_names_the_step_that_failed_or_stalled() {
        let mut trace = CloudTrace::default();
        trace.begin(Step::Send);
        trace.end();
        trace.begin(Step::Wait);
        trace.failed(12002);
        assert!(trace.send_ms.is_some() && trace.wait_ms.is_some());
        assert_eq!(trace.stopped_in, Some(Step::Wait));
        assert_eq!(trace.error_code, Some(12002));
        assert!(!trace.abandoned);

        let mut stalled = CloudTrace::default();
        stalled.begin(Step::Send);
        stalled.abandon();
        assert_eq!(stalled.stopped_in, Some(Step::Send));
        assert!(stalled.abandoned && stalled.send_ms.is_some());
        // A request that had ended is left as it was.
        let mut ended = CloudTrace::default();
        ended.abandon();
        assert!(!ended.abandoned && ended.stopped_in.is_none());
    }
}
