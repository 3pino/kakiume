//! Shared background inference. The queue holds at most one waiting task per
//! context; replies are revision checked, and no worker touches a UI/core pointer.
use crate::{config::Settings, diag, input::InputText, kanji, learning, restructure, search};
mod live;
use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Backend {
    Zenz,
    Dictionary,
}

#[derive(Clone, Debug)]
pub(crate) struct Options {
    pub backend: Backend,
    pub model: PathBuf,
    pub right_context: bool,
    pub inference_limit: usize,
    /// How many candidates a clause lists at most (`usize::MAX`: as many as
    /// the search finds).
    pub candidates: usize,
    pub threads: i32,
    pub gpu_layers: u32,
    /// Logit margin the model needs before it replaces the dictionary's draft.
    pub margin: f32,
    /// Live conversion gives the model only the clauses that cover the last
    /// `live_window` characters of the reading; 0 gives it all of it.
    pub live_window: usize,
    /// How many characters of converted text before the window the model sees
    /// (whole clauses, so at least this many when there are that many).
    pub live_context: usize,
    /// Dictionary words written with Latin letters ("PC", "3D") may be offered.
    pub english: bool,
    /// Dictionary words written with digits ("5回", "1") may be offered.
    pub numbers: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            backend: Backend::Zenz,
            model: PathBuf::new(),
            right_context: true,
            inference_limit: 2,
            candidates: usize::MAX,
            threads: 2,
            gpu_layers: 0,
            margin: 1.0,
            live_window: 15,
            live_context: 15,
            english: true,
            numbers: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Task {
    Live(InputText),
    Focus {
        reading: String,
        source: Option<InputText>,
        candidates: Vec<String>,
        /// The previous clause (reading, surface), for learned pairs.
        before: Option<(String, String)>,
        left: String,
        right: String,
    },
}
fn same_task(before: Option<&Task>, after: Option<&Task>) -> bool {
    match (before, after) {
        (
            Some(Task::Focus {
                reading: a,
                source: ai,
                candidates: ac,
                before: ab,
                left: al,
                right: ar,
            }),
            Some(Task::Focus {
                reading: b,
                source: bi,
                candidates: bc,
                before: bb,
                left: bl,
                right: br,
            }),
        ) => {
            a == b
                && ai == bi
                && ab == bb
                && al == bl
                && ar == br
                && ac.len() == bc.len()
                && (ac == bc || {
                    let set: HashSet<&str> = bc.iter().map(String::as_str).collect();
                    ac.iter().all(|candidate| set.contains(candidate.as_str()))
                })
        }
        _ => before == after,
    }
}

#[derive(Clone, Debug)]
pub(crate) struct LiveRun {
    pub input: InputText,
    pub path: Option<search::Candidate>,
}
#[derive(Clone, Debug)]
pub(crate) enum Reply {
    /// `input` is the task's own. The runs are regrouped (`restructure::groups`), which joins
    /// runs that a deletion had left apart, so put together they need not compare equal to it.
    Live {
        input: InputText,
        runs: Vec<LiveRun>,
    },
    Focus(Vec<String>),
}
#[derive(Default)]
struct Mailbox {
    revision: u64,
    queued: bool,
    running: bool,
    /// With the settings of the context which asks: one worker serves contexts of different settings.
    request: Option<(Task, Arc<Settings>)>,
    requested_at: Option<Instant>,
    result: Option<(Reply, Option<String>)>,
    /// What live conversion decided last, per input group; dropped with the input.
    memos: Vec<Option<live::Memo>>,
    epoch: u64,
    counts: Counts,
}

/// What became of the requests for one input, for the log. Counts and times only.
#[derive(Default)]
struct Counts {
    requests: u32,
    /// Replaced by a newer request before the worker took them.
    replaced: u32,
    started: u32,
    /// Finished after the input had changed: the answer is dropped.
    outdated: u32,
    answered: u32,
    applied: u32,
    /// Answers for another input than the one being typed.
    rejected: u32,
    /// Answered without the model, which gave an error.
    failed: u32,
    panicked: u32,
    max_queued: Duration,
    max_run: Duration,
}
impl std::fmt::Display for Counts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "requests={} replaced={} started={} outdated={} answered={} applied={} rejected={} failed={} panicked={} max_queued_ms={} max_run_ms={}",
            self.requests,
            self.replaced,
            self.started,
            self.outdated,
            self.answered,
            self.applied,
            self.rejected,
            self.failed,
            self.panicked,
            self.max_queued.as_millis(),
            self.max_run.as_millis(),
        )
    }
}

/// What a worker is doing, for the log: a slow or stuck one shows as busy for a long time.
#[derive(Default)]
struct Status {
    /// Empty until the worker has started on the model.
    model: &'static str,
    busy: Option<Instant>,
}

pub(crate) struct Client {
    worker: Option<Arc<Worker>>,
    mailbox: Arc<Mutex<Mailbox>>,
    task: Option<Task>,
    /// When a conversion the user asked for began to wait for its answer.
    waiting: Option<Instant>,
    pub error: String,
}
// Workers (and their loaded models) stay alive while any context exists. A
// session switch then never joins a busy worker on the UI thread or reloads
// the model; the last context to close joins only idle or finishing workers.
#[derive(Default)]
struct Registry {
    workers: Vec<Entry>,
    /// Workers of a model the settings no longer name: each ends after what it is doing.
    retired: Vec<Arc<Worker>>,
    clients: usize,
}
struct Entry {
    model: Model,
    worker: Arc<Worker>,
    superseded: bool,
}
/// What a worker is made from. Other changes of the settings keep the worker and its loaded model.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Model {
    backend: Backend,
    path: PathBuf,
    /// The file as it was, so that another model put in its place is loaded.
    stamp: Option<(u64, Option<SystemTime>)>,
    gpu_layers: u32,
    threads: i32,
}
impl Model {
    fn of(settings: &Settings) -> Self {
        let options = &settings.conversion;
        let path = match options.backend {
            Backend::Zenz => crate::layout::current_model(&options.model),
            Backend::Dictionary => PathBuf::new(),
        };
        let stamp = std::fs::metadata(&path).ok().map(|meta| (meta.len(), meta.modified().ok()));
        Self {
            backend: options.backend,
            path,
            stamp,
            gpu_layers: options.gpu_layers,
            threads: options.threads,
        }
    }
}
impl Registry {
    fn keep_only(&mut self, model: &Model) {
        for entry in &mut self.workers {
            // Only a loaded model is worth ending: conversion modes use the dictionary's worker.
            entry.superseded = entry.model.backend == Backend::Zenz && entry.model != *model;
        }
        self.retire();
    }

    // A worker no context holds any more is let go without waiting for it.
    fn retire(&mut self) {
        let mut index = 0;
        while index < self.workers.len() {
            let entry = &mut self.workers[index];
            match Arc::get_mut(&mut entry.worker).filter(|_| entry.superseded) {
                Some(worker) => {
                    worker.sender.take();
                    self.retired.push(self.workers.remove(index).worker);
                }
                None => index += 1,
            }
        }
        // Joining one which has ended takes no time.
        self.retired.retain(|worker| !worker.stopped());
    }
}
/// The default settings are now these: workers of another model end once no context uses them.
pub(crate) fn follow_model(settings: &Settings) {
    // The workers of this process are shared by its tests.
    if !cfg!(test) {
        let model = Model::of(settings);
        registry().keep_only(&model);
    }
}
fn registry() -> std::sync::MutexGuard<'static, Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}
impl Default for Client {
    fn default() -> Self {
        registry().clients += 1;
        Self {
            worker: None,
            mailbox: Arc::default(),
            task: None,
            waiting: None,
            error: String::new(),
        }
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.report(None);
        {
            let mut mailbox = lock(&self.mailbox);
            mailbox.revision = mailbox.revision.wrapping_add(1);
            mailbox.request = None;
            mailbox.result = None;
        }
        self.worker = None;
        let ended = {
            let mut registry = registry();
            registry.clients -= 1;
            if registry.clients == 0 {
                Some((std::mem::take(&mut registry.workers), std::mem::take(&mut registry.retired)))
            } else {
                registry.retire();
                None
            }
        };
        drop(ended); // Join outside the registry lock.
    }
}
impl Client {
    pub fn warm_up(&mut self, settings: &Arc<Settings>) {
        if !cfg!(test)
            && self.worker.is_none()
            && settings.conversion.backend == Backend::Zenz
            && crate::layout::current_model(&settings.conversion.model).is_file()
        {
            self.worker = Some(shared_worker(settings));
        }
    }
    pub fn submit(&mut self, settings: &Arc<Settings>, task: Option<Task>) {
        if same_task(self.task.as_ref(), task.as_ref()) {
            return;
        }
        if task.is_none() {
            self.report(Some(settings));
        }
        self.task = task.clone();
        self.retire_stopped_worker();
        let mut mailbox = lock(&self.mailbox);
        mailbox.revision = mailbox.revision.wrapping_add(1);
        mailbox.result = None;
        if task.is_none() {
            mailbox.memos.clear();
            mailbox.epoch = mailbox.epoch.wrapping_add(1);
        } else {
            if mailbox.request.is_some() {
                mailbox.counts.replaced += 1;
            }
            mailbox.counts.requests += 1;
            mailbox.requested_at = Some(Instant::now());
        }
        mailbox.request = task.map(|task| (task, settings.clone()));
        if mailbox.request.is_some() && !mailbox.queued {
            let worker = self.worker.get_or_insert_with(|| shared_worker(settings));
            mailbox.queued = true;
            if worker
                .sender
                .as_ref()
                .expect("worker sender")
                .send(Arc::downgrade(&self.mailbox))
                .is_err()
            {
                mailbox.queued = false;
                mailbox.request = None;
                self.error = "zenz worker stopped; using dictionary conversion".into();
            }
        }
    }
    // A worker ends early only by a failure outside its tasks; its queue takes nothing more.
    fn retire_stopped_worker(&mut self) {
        if !self.worker.as_ref().is_some_and(|worker| worker.stopped()) {
            return;
        }
        diag::conversion(
            diag::Level::Error,
            &format!("worker stopped unexpectedly {}", self.state(None)),
        );
        self.worker = None;
        let mut mailbox = lock(&self.mailbox);
        mailbox.queued = false;
        mailbox.running = false;
    }
    pub fn poll(&mut self) -> Option<Reply> {
        let (reply, warning) = lock(&self.mailbox).result.take()?;
        self.error = warning.unwrap_or_default();
        Some(reply)
    }
    pub fn pending(&self) -> bool {
        let mailbox = lock(&self.mailbox);
        mailbox.request.is_some() || mailbox.running || mailbox.result.is_some()
    }
    /// An answer was used.
    pub fn applied(&mut self) {
        lock(&self.mailbox).counts.applied += 1;
    }
    /// An answer was for another input than the one being typed, and is dropped.
    pub fn rejected(&mut self, settings: &Settings) {
        let first = {
            let mut mailbox = lock(&self.mailbox);
            mailbox.counts.rejected += 1;
            mailbox.counts.rejected == 1
        };
        if first {
            diag::conversion(
                diag::Level::Warn,
                &format!("answer rejected {}", self.state(Some(settings))),
            );
        }
    }
    /// The user asked for a conversion that has no answer yet.
    pub fn wait(&mut self, settings: &Settings, chars: usize) {
        self.waiting.get_or_insert_with(Instant::now);
        diag::conversion(
            diag::Level::Info,
            &format!(
                "convert waiting chars={chars} {}",
                self.state(Some(settings))
            ),
        );
    }
    /// Ends the wait: `how` is `answered`, `dictionary` (asked again) or `abandoned` (the
    /// input changed or was cancelled).
    pub fn stop_waiting(&mut self, how: &str, settings: &Settings) {
        let Some(since) = self.waiting.take() else {
            return;
        };
        diag::conversion(
            diag::Level::Info,
            &format!(
                "convert {how} wait_ms={} {}",
                since.elapsed().as_millis(),
                self.state(Some(settings))
            ),
        );
    }
    // The version, and the worker, model and dictionary as they are now.
    fn state(&self, settings: Option<&Settings>) -> String {
        let (worker, model) = self.worker.as_ref().map_or_else(
            || ("none".to_owned(), "none"),
            |worker| {
                let status = lock(&worker.status);
                let doing = if worker.stopped() {
                    "stopped".to_owned()
                } else {
                    status.busy.map_or_else(
                        || "idle".to_owned(),
                        |since| format!("busy:{}ms", since.elapsed().as_millis()),
                    )
                };
                let model = match status.model {
                    "" => "starting",
                    model => model,
                };
                (doing, model)
            },
        );
        let mut state = format!("v={VERSION} worker={worker} model={model}");
        if let Some(settings) = settings {
            state.push_str(" dictionary=");
            state.push_str(settings.dictionary_state());
        }
        state
    }
    // One line for what became of the requests for an input, when it ends.
    fn report(&mut self, settings: Option<&Settings>) {
        let (counts, unfinished) = {
            let mut mailbox = lock(&self.mailbox);
            if mailbox.counts.requests == 0 {
                return;
            }
            let unfinished = mailbox.request.is_some() || mailbox.running;
            (std::mem::take(&mut mailbox.counts), unfinished)
        };
        let unanswered = self.waiting.take().map(|since| since.elapsed().as_millis());
        let level = if unanswered.is_some() || counts.rejected > 0 || counts.panicked > 0 {
            diag::Level::Warn
        } else {
            diag::Level::Info
        };
        let unanswered =
            unanswered.map_or_else(String::new, |ms| format!(" convert_unanswered_ms={ms}"));
        diag::conversion(
            level,
            &format!(
                "input ended {counts} unfinished={unfinished}{unanswered} {}",
                self.state(settings)
            ),
        );
    }
    #[cfg(test)]
    pub fn with_evaluator(settings: Arc<Settings>, evaluator: Box<dyn Evaluator + Send>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let status = Arc::<Mutex<Status>>::default();
        let shared = status.clone();
        drop(settings); // Each request brings its own.
        let thread = std::thread::spawn(move || run_queue(receiver, evaluator, &shared));
        let mut client = Self::default();
        client.worker = Some(Arc::new(Worker {
            sender: Some(sender),
            thread: Some(thread),
            status,
        }));
        client
    }
}

struct Worker {
    sender: Option<mpsc::Sender<Weak<Mutex<Mailbox>>>>,
    thread: Option<JoinHandle<()>>,
    status: Arc<Mutex<Status>>,
}
impl Worker {
    fn stopped(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        // Do not let a detached native thread execute after a Windows DLL unload.
        self.sender.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn shared_worker(settings: &Arc<Settings>) -> Arc<Worker> {
    let model = Model::of(settings);
    let mut registry = registry();
    if let Some(entry) = registry
        .workers
        .iter_mut()
        .find(|entry| entry.model == model && !entry.worker.stopped())
    {
        entry.superseded = false;
        return entry.worker.clone();
    }
    registry.workers.retain(|entry| !entry.worker.stopped());
    let (sender, receiver) = mpsc::channel();
    let made = model.clone();
    let status = Arc::<Mutex<Status>>::default();
    let shared = status.clone();
    diag::conversion(diag::Level::Info, &format!("worker starting v={VERSION}"));
    let thread = std::thread::spawn(move || {
        #[cfg(feature = "zenz")]
        native::run(made, receiver, &shared);
        #[cfg(not(feature = "zenz"))]
        {
            drop(made);
            lock(&shared).model = "off";
            run_queue(
                receiver,
                Box::new(Unavailable("built without the zenz feature".into())),
                &shared,
            );
        }
    });
    let worker = Arc::new(Worker {
        sender: Some(sender),
        thread: Some(thread),
        status,
    });
    registry.workers.push(Entry {
        model,
        worker: worker.clone(),
        superseded: false,
    });
    worker
}

/// A draft token the model would not have written (teacher forcing).
#[derive(Clone, Debug)]
pub(crate) struct Disagreement {
    /// Draft bytes covered by the disputed token.
    pub span: std::ops::Range<usize>,
    /// Logit of the model's token minus the logit of the draft token.
    pub margin: f32,
    /// Draft bytes before the token followed by the model's token.
    pub prefix: Vec<u8>,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Evaluation {
    /// In draft order. Later entries are conditioned on the draft, not on the
    /// earlier corrections, so they stay valid when an earlier one is rejected.
    pub disagreements: Vec<Disagreement>,
}
/// Draft bytes that reproduce learned history. zenz may change them only when
/// its margin reaches `min_margin`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Guard {
    pub bytes: std::ops::Range<usize>,
    pub min_margin: f32,
}
impl Evaluation {
    /// An unconditional correction (no margin information).
    #[cfg(test)]
    pub fn repair(prefix: Option<Vec<u8>>) -> Self {
        Self {
            disagreements: prefix
                .into_iter()
                .map(|prefix| Disagreement {
                    span: 0..0,
                    margin: f32::INFINITY,
                    prefix,
                })
                .collect(),
        }
    }
    /// The first correction the model is sure enough of: its margin reaches
    /// `floor` (a near tie leaves the dictionary's draft alone) and no learned
    /// guard vetoes it.
    pub fn correction(&self, guards: &[Guard], floor: f32) -> Option<&[u8]> {
        self.disagreements
            .iter()
            .find(|disagreement| {
                disagreement.margin >= floor
                    && !guards.iter().any(|guard| {
                        disagreement.span.start < guard.bytes.end
                            && guard.bytes.start < disagreement.span.end
                            && disagreement.margin < guard.min_margin
                    })
            })
            .map(|disagreement| disagreement.prefix.as_slice())
    }
}
pub(crate) trait Evaluator {
    fn evaluate(
        &mut self,
        reading: &str,
        left: &str,
        right: &str,
        text: &str,
    ) -> Result<Evaluation, String>;
}
struct Unavailable(String);
impl Evaluator for Unavailable {
    fn evaluate(&mut self, _: &str, _: &str, _: &str, _: &str) -> Result<Evaluation, String> {
        Err(self.0.clone())
    }
}

fn evaluate(
    evaluator: &mut dyn Evaluator,
    reading: &str,
    left: &str,
    right: &str,
    text: &str,
) -> Result<Evaluation, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        evaluator.evaluate(reading, left, right, text)
    }))
    .unwrap_or_else(|_| Err("zenz inference panicked; using dictionary conversion".into()))
}

fn japanese(reading: &str) -> bool {
    reading.chars().any(|ch| ('ぁ'..='ヺ').contains(&ch))
        && !reading
            .chars()
            .any(|ch| ('\u{ee00}'..='\u{ee07}').contains(&ch))
}

fn run_queue(
    receiver: mpsc::Receiver<Weak<Mutex<Mailbox>>>,
    mut evaluator: Box<dyn Evaluator + '_>,
    status: &Mutex<Status>,
) {
    for mailbox in receiver {
        let Some(mailbox) = mailbox.upgrade() else {
            continue;
        };
        let (revision, task, settings, mut memos, epoch) = {
            let mut state = lock(&mailbox);
            state.queued = false;
            let Some((task, settings)) = state.request.take() else {
                continue;
            };
            state.running = true;
            let queued = state.requested_at.map_or(Duration::ZERO, |at| at.elapsed());
            state.counts.started += 1;
            state.counts.max_queued = state.counts.max_queued.max(queued);
            let memos = std::mem::take(&mut state.memos);
            (state.revision, task, settings, memos, state.epoch)
        };
        let current = || lock(&mailbox).revision == revision;
        let started = Instant::now();
        lock(status).busy = Some(started);
        let (reply, warning, panicked) = guarded(task, |task| {
            answer(&settings, &mut *evaluator, task, &mut memos, &current)
        });
        lock(status).busy = None;
        let mut state = lock(&mailbox);
        state.running = false;
        if state.epoch == epoch {
            // A panic may have left the memos half made.
            state.memos = if panicked { Vec::new() } else { memos };
            let counts = &mut state.counts;
            counts.max_run = counts.max_run.max(started.elapsed());
            counts.failed += u32::from(warning.is_some() && !panicked);
            counts.panicked += u32::from(panicked);
        }
        let outdated = state.revision != revision;
        if state.epoch == epoch {
            state.counts.outdated += u32::from(outdated);
            state.counts.answered += u32::from(!outdated);
        }
        if !outdated {
            state.result = Some((reply, warning));
        }
        drop(state);
        if panicked {
            // No message: it can quote the text.
            diag::conversion(
                diag::Level::Error,
                &format!("conversion panicked v={VERSION}"),
            );
        }
    }
}

/// Runs one task. A panic outside the model (dictionary search, regrouping) must not end the
/// thread: every conversion after it would wait for an answer that never comes. The text is
/// then left as typed.
fn guarded(
    task: Task,
    run: impl FnOnce(Task) -> (Reply, Option<String>),
) -> (Reply, Option<String>, bool) {
    let kept = task.clone();
    match catch_unwind(AssertUnwindSafe(|| run(task))) {
        Ok((reply, warning)) => (reply, warning, false),
        Err(_) => {
            let reply = match kept {
                Task::Live(input) => Reply::Live {
                    runs: restructure::groups(input.clone())
                        .into_iter()
                        .map(|input| LiveRun { input, path: None })
                        .collect(),
                    input,
                },
                Task::Focus { candidates, .. } => Reply::Focus(candidates),
            };
            let warning = "conversion failed; the text is left as typed".to_owned();
            (reply, Some(warning), true)
        }
    }
}

/// The dictionary's own answer for `input`, without the model: for a conversion asked again
/// while the model has not answered. The dictionary must be loaded.
pub(crate) fn dictionary_runs(settings: &Settings, input: InputText) -> Vec<LiveRun> {
    let (reply, _) = answer(
        settings,
        &mut Unavailable(String::new()),
        Task::Live(input),
        &mut Vec::new(),
        &|| true,
    );
    match reply {
        Reply::Live { runs, .. } => runs,
        Reply::Focus(_) => Vec::new(),
    }
}

fn answer(
    settings: &Settings,
    evaluator: &mut dyn Evaluator,
    task: Task,
    memos: &mut Vec<Option<live::Memo>>,
    current: &dyn Fn() -> bool,
) -> (Reply, Option<String>) {
    let mut warning = None;
    // Wait for lazy dictionary/history/user-dictionary startup on the worker thread.
    let dict = settings.wait_dictionary();
    // One history snapshot per task: draft, guards and repairs agree.
    let learned = settings.learning.as_ref().map(|store| store.index());
    let learned = learned.as_deref();
    let user = settings.user_dictionary.as_ref().map(|store| store.words());
    let user = user.as_deref();
    let reply = match task {
        Task::Live(input) => {
            let mut left = String::new();
            let mut runs = Vec::new();
            for (index, input) in restructure::groups(input.clone()).into_iter().enumerate() {
                if !current() {
                    break;
                }
                let prepared = restructure::Prepared::new(&input, dict);
                let path = if input.0.iter().all(|run| {
                    run.alternatives.is_empty() && (!run.fixed || run.split || run.merge)
                }) {
                    dict.and_then(|dict| {
                        let lexicon = search::Lexicon {
                            dict,
                            learned,
                            user,
                            before: None,
                        };
                        let mut best = prepared.paths(lexicon, 9, None).into_iter().next()?;
                        if settings.conversion.backend == Backend::Zenz
                            && input.0.iter().any(|run| !run.fixed)
                            && japanese(&kanji::spoken(dict, &prepared.reading, &best.pieces))
                        {
                            let options = &settings.conversion;
                            let window = live::window(
                                options,
                                &prepared,
                                &best,
                                memos.get(index).and_then(Option::as_ref),
                                &left,
                            );
                            let (reading, context, draft, pieces, before) = match &window {
                                Some(window) => (
                                    window.reading.as_str(),
                                    window.left.as_str(),
                                    window.text.as_str(),
                                    &window.pieces,
                                    window.before.as_str(),
                                ),
                                None => (
                                    prepared.reading.as_str(),
                                    if options.live_window > 0 {
                                        live::tail(&left, options.live_context)
                                    } else {
                                        left.as_str()
                                    },
                                    best.text.as_str(),
                                    &best.pieces,
                                    "",
                                ),
                            };
                            // The model reads kana: kanji typed without a reading
                            // are given to it as the draft reads them.
                            let spoken = kanji::spoken(dict, reading, pieces);
                            match evaluate(&mut *evaluator, &spoken, context, "", draft) {
                                Ok(evaluation) => {
                                    let guards = learning::guards(
                                        learned,
                                        user.map(|user| (user, dict)),
                                        reading,
                                        pieces,
                                    );
                                    let constraint = match evaluation
                                        .correction(&guards, options.margin)
                                    {
                                        // What precedes the window is kept as it is.
                                        Some(prefix) => Some([before.as_bytes(), prefix].concat()),
                                        None if window.as_ref().is_some_and(|w| w.anchored) => {
                                            Some([before, draft].concat().into_bytes())
                                        }
                                        None => None,
                                    };
                                    if let Some(fixed) = constraint.and_then(|constraint| {
                                        prepared
                                            .paths(lexicon, 2, Some(&constraint))
                                            .into_iter()
                                            .next()
                                    }) {
                                        best = fixed;
                                    }
                                    if memos.len() <= index {
                                        memos.resize(index + 1, None);
                                    }
                                    memos[index] = Some(live::Memo::new(&prepared, &best));
                                }
                                Err(error) => warning = Some(error),
                            }
                        }
                        Some(best)
                    })
                } else {
                    None
                };
                left.push_str(
                    path.as_ref()
                        .map_or(prepared.literal(), |path| path.text.as_str()),
                );
                runs.push(LiveRun { input, path });
            }
            Reply::Live { input, runs }
        }
        Task::Focus {
            reading,
            source,
            candidates,
            before,
            left,
            right,
        } => {
            // Only the first candidate is decided by the model: it checks the
            // dictionary's best path and, where it disagrees, repairs it with a
            // constrained dictionary search. The other candidates keep their
            // dictionary order, so the cost does not grow with their number.
            let mut result = candidates.clone();
            if settings.conversion.backend == Backend::Zenz
                && (japanese(&reading) || kanji::has_kanji(&reading))
            {
                if let (Some(dict), Some(first)) = (dict, candidates.first()) {
                    let prepared = source
                        .as_ref()
                        .map(|input| restructure::Prepared::new(input, Some(dict)));
                    let before = before.as_ref().map(|(r, s)| (r.as_str(), s.as_str()));
                    let lexicon = search::Lexicon {
                        dict,
                        learned,
                        user,
                        before,
                    };
                    let mut draft = first.clone();
                    for _ in 0..settings.conversion.inference_limit {
                        if !current() {
                            break;
                        }
                        let spoken = if kanji::has_kanji(&reading) {
                            search::exact_path(lexicon, &reading, &draft).map_or_else(
                                || std::borrow::Cow::from(reading.as_str()),
                                |path| kanji::spoken(dict, &reading, &path.pieces),
                            )
                        } else {
                            reading.as_str().into()
                        };
                        let evaluation = evaluate(&mut *evaluator, &spoken, &left, &right, &draft);
                        let guards = focus_guards(learned, user, dict, before, &reading, &draft);
                        match evaluation
                            .as_ref()
                            .map(|e| e.correction(&guards, settings.conversion.margin))
                        {
                            Ok(Some(prefix)) => {
                                let path = prepared.as_ref().map_or_else(
                                    || search::with_prefix(lexicon, &reading, prefix),
                                    |input| {
                                        input.paths(lexicon, 2, Some(prefix)).into_iter().next()
                                    },
                                );
                                let Some(path) = path else {
                                    break;
                                };
                                if path.text == draft {
                                    break;
                                }
                                draft = path.text;
                            }
                            Ok(None) => break,
                            Err(error) => {
                                warning = Some(error.clone());
                                break;
                            }
                        }
                    }
                    if warning.is_none() && draft != *first {
                        result.retain(|text| text != &draft);
                        result.insert(0, draft);
                    }
                }
            }
            let mut seen = HashSet::new();
            let mut unique = Vec::new();
            for text in result {
                if unique.len() >= settings.conversion.candidates {
                    break;
                }
                if seen.insert(text.clone()) {
                    unique.push(text);
                }
            }
            if !seen.contains(&reading) && candidates.contains(&reading) {
                if unique.len() == settings.conversion.candidates {
                    unique.pop();
                }
                unique.push(reading);
            }
            Reply::Focus(unique)
        }
    };
    (reply, warning)
}

// A focused clause draft is only a string: recover its dictionary pieces to
// find learned words inside it, and guard the whole clause if it was learned.
fn focus_guards(
    learned: Option<&learning::Index>,
    user: Option<&crate::userdict::Words>,
    dict: &crate::dictionary::Dictionary,
    before: Option<(&str, &str)>,
    reading: &str,
    draft: &str,
) -> Vec<Guard> {
    let mut guards = search::exact_path(dict, reading, draft)
        .map(|path| {
            learning::guards(
                learned,
                user.map(|user| (user, dict)),
                reading,
                &path.pieces,
            )
        })
        .unwrap_or_default();
    // The dictionary path cannot contain a registered word: guard the clause itself.
    if let Some(user) = user.filter(|user| {
        user.lookup(dict, reading)
            .iter()
            .any(|word| word.surface == draft)
    }) {
        guards.push(Guard {
            bytes: 0..draft.len(),
            min_margin: user.guard_margin,
        });
    }
    let Some(index) = learned.filter(|index| !index.is_empty()) else {
        return guards;
    };
    let whole = index.get(reading, draft).map(|learned| learned.margin);
    // A pair learned after the previous clause protects the whole clause.
    let pair = before.and_then(|(before_reading, before_surface)| {
        index
            .following(before_reading, before_surface)
            .iter()
            .find(|pair| pair.reading == reading && pair.surface == draft)
            .map(|pair| pair.margin)
    });
    for margin in [whole, pair].into_iter().flatten() {
        guards.push(Guard {
            bytes: 0..draft.len(),
            min_margin: margin,
        });
    }
    guards
}

#[cfg(feature = "zenz")]
mod native;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worker_survives_session_churn_while_any_context_lives() {
        let mut settings = crate::config::defaults().unwrap();
        settings.conversion.model =
            std::path::PathBuf::from("/nonexistent/kakiume-test-churn.gguf");
        let settings = Arc::new(settings);
        let task = Some(Task::Focus {
            reading: "A".into(),
            source: None,
            candidates: vec!["A".into()],
            before: None,
            left: String::new(),
            right: String::new(),
        });
        let keepalive = Client::default(); // Never submits, like the TSF service's idle context.
        let mut first = Client::default();
        first.submit(&settings, task.clone());
        let worker = Arc::downgrade(first.worker.as_ref().unwrap());
        drop(first); // Dropping a busy session must not join or unload the worker.
        let mut second = Client::default();
        second.submit(&settings, task);
        assert!(Arc::ptr_eq(
            &worker.upgrade().expect("worker kept alive"),
            second.worker.as_ref().unwrap()
        ));
        drop(second);
        drop(keepalive);
        // Other tests may still own contexts concurrently; the worker is joined
        // only when the process-wide context count reaches zero.
    }
    #[test]
    fn a_worker_of_another_model_ends_once_no_context_uses_it() {
        let mut settings = crate::config::defaults().unwrap();
        settings.conversion.model = std::path::PathBuf::from("/nonexistent/one.gguf");
        let one = Model::of(&settings);
        // Other settings of the same model keep the worker.
        settings.conversion.candidates = 3;
        assert_eq!(Model::of(&settings), one);
        settings.conversion.threads += 1;
        let two = Model::of(&settings);
        assert_ne!(one, two);
        let (sender, receiver) = mpsc::channel::<Weak<Mutex<Mailbox>>>();
        let worker = Arc::new(Worker {
            sender: Some(sender),
            thread: Some(std::thread::spawn(move || for _ in receiver {})),
            status: Arc::default(),
        });
        let mut registry = Registry::default();
        registry.workers.push(Entry {
            model: one,
            worker: worker.clone(),
            superseded: false,
        });
        // A context still uses it.
        registry.keep_only(&two);
        assert_eq!(registry.workers.len(), 1);
        drop(worker);
        registry.retire();
        assert!(registry.workers.is_empty());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !registry.retired.is_empty() {
            assert!(std::time::Instant::now() < deadline, "still running");
            std::thread::sleep(std::time::Duration::from_millis(1));
            registry.retire();
        }
    }
    #[test]
    fn a_task_that_panics_answers_with_the_text_as_typed() {
        let mut input = InputText::default();
        input.push_str("かな");
        let (reply, warning, panicked) = guarded(Task::Live(input.clone()), |_| panic!("test"));
        assert!(panicked && warning.is_some());
        let Reply::Live { input: of, runs } = reply else {
            panic!("a live reply");
        };
        assert_eq!(of, input);
        assert!(runs.iter().all(|run| run.path.is_none()));
    }
    #[test]
    fn a_stopped_worker_is_replaced() {
        let mut settings = crate::config::defaults().unwrap();
        settings.conversion.model =
            std::path::PathBuf::from("/nonexistent/kakiume-test-stopped.gguf");
        let settings = Arc::new(settings);
        let thread = std::thread::spawn(|| {});
        while !thread.is_finished() {
            std::thread::yield_now();
        }
        let mut client = Client::default();
        client.worker = Some(Arc::new(Worker {
            sender: Some(mpsc::channel().0),
            thread: Some(thread),
            status: Arc::default(),
        }));
        client.submit(
            &settings,
            Some(Task::Focus {
                reading: "A".into(),
                source: None,
                candidates: vec!["A".into()],
                before: None,
                left: String::new(),
                right: String::new(),
            }),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while client.poll().is_none() {
            assert!(std::time::Instant::now() < deadline, "no answer");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    #[test]
    fn shared_worker_has_separate_context_mailboxes() {
        let mut settings = crate::config::defaults().unwrap();
        settings.conversion.model =
            std::path::PathBuf::from("/nonexistent/kakiume-test-no-model.gguf");
        let settings = Arc::new(settings);
        let mut a = Client::default();
        let mut b = Client::default();
        let task = |text: &str| {
            Some(Task::Focus {
                reading: text.into(),
                source: None,
                candidates: vec![text.into()],
                before: None,
                left: String::new(),
                right: String::new(),
            })
        };
        a.submit(&settings, task("A"));
        b.submit(&settings, task("B"));
        assert!(Arc::ptr_eq(
            a.worker.as_ref().unwrap(),
            b.worker.as_ref().unwrap()
        ));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut replies = [None, None];
        while replies.iter().any(Option::is_none) {
            assert!(std::time::Instant::now() < deadline);
            if replies[0].is_none() {
                replies[0] = a.poll();
            }
            if replies[1].is_none() {
                replies[1] = b.poll();
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(matches!(replies[0].as_ref(), Some(Reply::Focus(values)) if values == &["A"]));
        assert!(matches!(replies[1].as_ref(), Some(Reply::Focus(values)) if values == &["B"]));
    }
}
