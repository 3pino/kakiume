//! Shared background inference. The queue holds at most one waiting task per
//! context; replies are revision checked, and no worker touches a UI/core pointer.
use crate::{config::Settings, input::InputText, kanji, learning, restructure, search};
mod live;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, OnceLock, Weak};
use std::thread::JoinHandle;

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
    Live(Vec<LiveRun>),
    Focus(Vec<String>),
}
#[derive(Default)]
struct Mailbox {
    revision: u64,
    queued: bool,
    running: bool,
    request: Option<Task>,
    result: Option<(Reply, Option<String>)>,
    /// What live conversion decided last, per input group; dropped with the input.
    memos: Vec<Option<live::Memo>>,
    epoch: u64,
}

pub(crate) struct Client {
    worker: Option<Arc<Worker>>,
    mailbox: Arc<Mutex<Mailbox>>,
    task: Option<Task>,
    pub error: String,
}
// Workers (and their loaded models) stay alive while any context exists. A
// session switch then never joins a busy worker on the UI thread or reloads
// the model; the last context to close joins only idle or finishing workers.
#[derive(Default)]
struct Registry {
    workers: HashMap<usize, Arc<Worker>>,
    clients: usize,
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
            error: String::new(),
        }
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        {
            let mut mailbox = self
                .mailbox
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            mailbox.revision = mailbox.revision.wrapping_add(1);
            mailbox.request = None;
            mailbox.result = None;
        }
        let retired = {
            let mut registry = registry();
            registry.clients -= 1;
            if registry.clients == 0 {
                std::mem::take(&mut registry.workers)
            } else {
                HashMap::new()
            }
        };
        drop(retired); // Join outside the registry lock.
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
        self.task = task.clone();
        let mut mailbox = self.mailbox.lock().expect("mailbox");
        mailbox.revision = mailbox.revision.wrapping_add(1);
        mailbox.result = None;
        if task.is_none() {
            mailbox.memos.clear();
            mailbox.epoch = mailbox.epoch.wrapping_add(1);
        }
        mailbox.request = task;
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
    pub fn poll(&mut self) -> Option<Reply> {
        let (reply, warning) = self.mailbox.lock().expect("mailbox").result.take()?;
        self.error = warning.unwrap_or_default();
        Some(reply)
    }
    pub fn pending(&self) -> bool {
        let mailbox = self.mailbox.lock().expect("mailbox");
        mailbox.request.is_some() || mailbox.running || mailbox.result.is_some()
    }
    #[cfg(test)]
    pub fn with_evaluator(settings: Arc<Settings>, evaluator: Box<dyn Evaluator + Send>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let thread = std::thread::spawn(move || run_queue(&settings, receiver, evaluator));
        let mut client = Self::default();
        client.worker = Some(Arc::new(Worker {
            sender: Some(sender),
            thread: Some(thread),
        }));
        client
    }
}

struct Worker {
    sender: Option<mpsc::Sender<Weak<Mutex<Mailbox>>>>,
    thread: Option<JoinHandle<()>>,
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
    let mut registry = registry();
    // The worker owns a settings clone, so this address cannot be reused while registered.
    let key = Arc::as_ptr(settings) as usize;
    if let Some(worker) = registry.workers.get(&key) {
        return worker.clone();
    }
    let (sender, receiver) = mpsc::channel();
    let settings = settings.clone();
    let thread = std::thread::spawn(move || {
        #[cfg(feature = "zenz")]
        native::run(settings, receiver);
        #[cfg(not(feature = "zenz"))]
        run_queue(
            &settings,
            receiver,
            Box::new(Unavailable("built without the zenz feature".into())),
        );
    });
    let worker = Arc::new(Worker {
        sender: Some(sender),
        thread: Some(thread),
    });
    registry.workers.insert(key, worker.clone());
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
    settings: &Settings,
    receiver: mpsc::Receiver<Weak<Mutex<Mailbox>>>,
    mut evaluator: Box<dyn Evaluator + '_>,
) {
    for mailbox in receiver {
        let Some(mailbox) = mailbox.upgrade() else {
            continue;
        };
        let (revision, task, mut memos, epoch) = {
            let mut state = mailbox.lock().expect("mailbox");
            state.queued = false;
            let Some(task) = state.request.take() else {
                continue;
            };
            state.running = true;
            let memos = std::mem::take(&mut state.memos);
            (state.revision, task, memos, state.epoch)
        };
        let current = || mailbox.lock().expect("mailbox").revision == revision;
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
                for (index, input) in restructure::groups(input).into_iter().enumerate() {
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
                                            Some(prefix) => {
                                                Some([before.as_bytes(), prefix].concat())
                                            }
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
                Reply::Live(runs)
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
                            let evaluation =
                                evaluate(&mut *evaluator, &spoken, &left, &right, &draft);
                            let guards =
                                focus_guards(learned, user, dict, before, &reading, &draft);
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
        let mut state = mailbox.lock().expect("mailbox");
        state.running = false;
        if state.epoch == epoch {
            state.memos = memos;
        }
        if state.revision == revision {
            state.result = Some((reply, warning));
        }
    }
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
