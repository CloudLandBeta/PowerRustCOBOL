// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The Visual Insight Studio's data, through the IDE** (spec 117 §4.1, T35).
//!
//! The Studio's canvas asks for each visual's data with a call frame; its server hands the frame, with the developer's
//! claims, to the caller this link gives it. The call goes to the project's development Backend — the one Run → Start
//! Backend and the Preview run — through that run's relay ([`crate::backend_run::Relay`]). When none listens, the first
//! call asks the IDE to start one (§4.1: the IDE starts the development backend) and every call waits for it; the app
//! says, once a frame, which relay is up ([`StudioLink::set_relay`]), takes the ask ([`StudioLink::take_wanted`]) and
//! tells the waiting calls when the Backend cannot be had ([`StudioLink::refuse`]).
//!
//! The Studio's **Ask** goes the same way (T86): its request waits here until the app, which holds the model connections,
//! takes it ([`StudioLink::take_questions`]) and answers with the request it started.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use cobolt_project_tools::insight_studio::{DataCall, DataCaller, ModelAsk, ModelCaller};

use crate::backend_run::{Relay, RelayError};
use crate::llm::LlmResponse;

/// How long a call waits for a Backend that is starting.
const START_WAIT: Duration = Duration::from_secs(60);

/// How long a call waits for its answer (a Backend's own call limit is shorter).
const CALL_WAIT: Duration = Duration::from_secs(120);

/// How long after a Backend started for the Studio failed before a call starts it again (T45). The canvas asks once per
/// visual and again on every redraw; without a pause, a Backend that cannot start (its port taken, a compile error) is
/// started over and over, and the Output panel fills with the same failure.
pub const RETRY_AFTER: Duration = Duration::from_secs(30);

/// Whether a call that finds no Backend may start one, `failed_at` being when the last start made for the Studio failed.
pub fn may_start(failed_at: Option<Instant>, now: Instant) -> bool {
    failed_at.map_or(true, |t| now.saturating_duration_since(t) >= RETRY_AFTER)
}

/// What a call that has no data says, in the IDE's language.
#[derive(Debug, Clone)]
pub struct LinkTexts {
    pub stopped: String,
    pub slow: String,
    /// The model did not answer in time.
    pub no_answer: String,
}

struct Inner {
    relay: Option<Relay>,
    /// A call is waiting for a Backend the app has not started yet.
    wanted: bool,
    /// How many times the Backend could not be had, and the last reason: a waiting call that saw fewer gives up with it.
    refusals: u64,
    refused: String,
    texts: LinkTexts,
    questions: Vec<(ModelAsk, Sender<Started>)>,
}

/// The model request the app started for a question, or why it could not.
pub type Started = Result<Receiver<LlmResponse>, String>;

/// How long a question waits for the model: local ones can take minutes to load.
const MODEL_WAIT: Duration = Duration::from_secs(300);

pub struct StudioLink {
    inner: Mutex<Inner>,
    changed: Condvar,
    /// Wakes the app when a call asks for a Backend, so an idle window still starts it.
    wake: Box<dyn Fn() + Send + Sync>,
    start_wait: Duration,
}

impl StudioLink {
    pub fn new(texts: LinkTexts, wake: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Self::with_wait(texts, wake, START_WAIT)
    }

    fn with_wait(texts: LinkTexts, wake: impl Fn() + Send + Sync + 'static, start_wait: Duration) -> Arc<Self> {
        Arc::new(StudioLink {
            inner: Mutex::new(Inner { relay: None, wanted: false, refusals: 0, refused: String::new(), texts, questions: Vec::new() }),
            changed: Condvar::new(),
            wake: Box::new(wake),
            start_wait,
        })
    }

    /// What the Studio's server calls with each frame.
    pub fn caller(self: &Arc<Self>) -> DataCaller {
        let link = self.clone();
        Arc::new(move |call: &DataCall| link.call(call))
    }

    /// What the Studio's server asks a model with.
    pub fn model(self: &Arc<Self>) -> ModelCaller {
        let link = self.clone();
        Arc::new(move |ask: &ModelAsk| link.ask(ask))
    }

    fn ask(&self, ask: &ModelAsk) -> Result<String, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let slow = {
            let mut inner = self.lock();
            inner.questions.push((ask.clone(), tx));
            inner.texts.no_answer.clone()
        };
        (self.wake)();
        let give_up = Instant::now() + MODEL_WAIT;
        let left = || give_up.saturating_duration_since(Instant::now());
        let answer = rx.recv_timeout(self.start_wait).map_err(|_| slow.clone())??;
        loop {
            match answer.recv_timeout(left()).map_err(|_| slow.clone())? {
                LlmResponse::Ok(text) => return Ok(text),
                LlmResponse::Err(why) => return Err(why),
                LlmResponse::Chunk(_) => {}
            }
        }
    }

    /// The questions that came since the last time; each is answered with the request the app starts for it.
    pub fn take_questions(&self) -> Vec<(ModelAsk, Sender<Started>)> {
        std::mem::take(&mut self.lock().questions)
    }

    /// The IDE's language changed.
    pub fn set_texts(&self, texts: LinkTexts) {
        self.lock().texts = texts;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn call(&self, call: &DataCall) -> Result<String, String> {
        let (relay, texts) = self.relay_or_wait()?;
        relay.call(&call.claims, &call.frame, CALL_WAIT).map_err(|e| match e {
            RelayError::Stopped => texts.stopped,
            RelayError::TimedOut => texts.slow,
            RelayError::Failed(why) => why,
        })
    }

    /// The running Backend's relay; when there is none, ask for one and wait.
    fn relay_or_wait(&self) -> Result<(Relay, LinkTexts), String> {
        let mut inner = self.lock();
        if let Some(relay) = &inner.relay {
            return Ok((relay.clone(), inner.texts.clone()));
        }
        let seen = inner.refusals;
        inner.wanted = true;
        (self.wake)();
        let give_up = Instant::now() + self.start_wait;
        loop {
            if let Some(relay) = &inner.relay {
                return Ok((relay.clone(), inner.texts.clone()));
            }
            if inner.refusals > seen {
                return Err(inner.refused.clone());
            }
            let now = Instant::now();
            if now >= give_up {
                return Err(inner.texts.slow.clone());
            }
            inner = self.changed.wait_timeout(inner, give_up - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Once a frame: the relay of the project's Backend when it listens, `None` otherwise.
    pub fn set_relay(&self, relay: Option<Relay>) {
        let mut inner = self.lock();
        let came_up = inner.relay.is_none() && relay.is_some();
        inner.relay = relay;
        if came_up {
            inner.wanted = false;
            self.changed.notify_all();
        }
    }

    /// Whether a call asked for a Backend since the last time; the ask is then the app's.
    pub fn take_wanted(&self) -> bool {
        std::mem::take(&mut self.lock().wanted)
    }

    /// The Backend cannot be had, for this reason: the calls waiting for it give up with it.
    pub fn refuse(&self, why: String) {
        let mut inner = self.lock();
        inner.refusals += 1;
        inner.refused = why;
        inner.wanted = false;
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T45: a failed start is not repeated by the calls that follow it, and is tried again after the pause.
    #[test]
    fn a_failed_start_waits_before_the_next() {
        let now = Instant::now();
        assert!(may_start(None, now), "never failed: start");
        assert!(!may_start(Some(now), now), "it just failed: the calls give up with the reason, nothing is started");
        assert!(!may_start(Some(now), now + RETRY_AFTER - Duration::from_millis(1)));
        assert!(may_start(Some(now), now + RETRY_AFTER), "after the pause, a call starts it again");
    }
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn texts() -> LinkTexts {
        LinkTexts { stopped: "stopped".into(), slow: "slow".into(), no_answer: "no answer".into() }
    }

    fn call() -> DataCall {
        DataCall { frame: "{}".into(), claims: Default::default() }
    }

    /// A question of the Studio's Ask waits for the app, which starts the request; its text is the answer.
    #[test]
    fn a_question_is_answered_with_the_request_the_app_starts() {
        let link = StudioLink::new(texts(), || {});
        let ask = |link: &Arc<StudioLink>| {
            let model = link.model();
            std::thread::spawn(move || model(&ModelAsk { system: "s".into(), turns: vec![("user".into(), "q".into())] }))
        };
        let taken = |link: &Arc<StudioLink>| {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(q) = link.take_questions().pop() {
                    return q;
                }
                assert!(Instant::now() < until, "the question did not come");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let waiting = ask(&link);
        let (asked, reply) = taken(&link);
        assert_eq!(asked.turns[0].1, "q");
        let (tx, rx) = std::sync::mpsc::channel();
        reply.send(Ok(rx)).unwrap();
        tx.send(LlmResponse::Chunk("{".into())).unwrap();
        tx.send(LlmResponse::Ok("{}".into())).unwrap();
        assert_eq!(waiting.join().unwrap(), Ok("{}".into()));
        let waiting = ask(&link);
        taken(&link).1.send(Err("no model".into())).unwrap();
        assert_eq!(waiting.join().unwrap(), Err("no model".into()));
    }

    /// With no Backend, a call wakes the app and asks for one; every call waiting gives up with the app's reason.
    #[test]
    fn a_call_asks_for_a_backend_and_hears_why_there_is_none() {
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let link = StudioLink::new(texts(), move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        let caller = link.caller();
        let waiting: Vec<_> = (0..3).map(|_| {
            let caller = caller.clone();
            std::thread::spawn(move || caller(&call()))
        }).collect();
        let deadline = Instant::now() + Duration::from_secs(5);
        while woken.load(Ordering::SeqCst) < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(link.take_wanted(), "the app is asked to start the Backend");
        assert!(!link.take_wanted(), "once");
        link.refuse("no Backend here".into());
        for w in waiting {
            assert_eq!(w.join().unwrap(), Err("no Backend here".into()));
        }
        // A later call asks again, rather than repeating an old refusal.
        let caller2 = caller.clone();
        let again = std::thread::spawn(move || caller2(&call()));
        while !link.take_wanted() {
            std::thread::sleep(Duration::from_millis(5));
        }
        link.refuse("still none".into());
        assert_eq!(again.join().unwrap(), Err("still none".into()));
    }

    /// A Backend that never comes up: the call gives up in time, with the IDE's words.
    #[test]
    fn a_call_gives_up_on_a_backend_that_does_not_come() {
        let link = StudioLink::with_wait(texts(), || {}, Duration::from_millis(50));
        assert_eq!(link.caller()(&call()), Err("slow".into()));
    }
}
