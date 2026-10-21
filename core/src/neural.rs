//! Shared background inference. The queue holds at most one waiting task per
//! context; replies are revision checked, and no worker touches a UI/core pointer.
use crate::{config::Settings, input::InputText, restructure, search};
use std::collections::HashMap;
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
    pub threads: i32,
    pub gpu_layers: u32,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            backend: Backend::Zenz,
            model: PathBuf::new(),
            right_context: false,
            inference_limit: 2,
            threads: 2,
            gpu_layers: 0,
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
                left: al,
                right: ar,
            }),
            Some(Task::Focus {
                reading: b,
                source: bi,
                candidates: bc,
                left: bl,
                right: br,
            }),
        ) => {
            a == b
                && ai == bi
                && al == bl
                && ar == br
                && ac.len() == bc.len()
                && ac.iter().all(|candidate| bc.contains(candidate))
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
    pub fn submit(&mut self, settings: &Arc<Settings>, task: Option<Task>) {
        if same_task(self.task.as_ref(), task.as_ref()) {
            return;
        }
        self.task = task.clone();
        let mut mailbox = self.mailbox.lock().expect("mailbox");
        mailbox.revision = mailbox.revision.wrapping_add(1);
        mailbox.result = None;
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

pub(crate) struct Evaluation {
    pub score: f64,
    pub correction: Option<Vec<u8>>,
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
        let (revision, task) = {
            let mut state = mailbox.lock().expect("mailbox");
            state.queued = false;
            let Some(task) = state.request.take() else {
                continue;
            };
            state.running = true;
            (state.revision, task)
        };
        let current = || mailbox.lock().expect("mailbox").revision == revision;
        let mut warning = None;
        let reply = match task {
            Task::Live(input) => {
                let mut left = String::new();
                let mut runs = Vec::new();
                for input in restructure::groups(input) {
                    if !current() {
                        break;
                    }
                    let prepared = restructure::Prepared::new(&input, settings.dictionary.as_ref());
                    let path = if input
                        .0
                        .iter()
                        .all(|run| run.alternatives.is_empty() && (!run.fixed || run.restruct))
                    {
                        settings.dictionary.as_ref().and_then(|dict| {
                            let mut best = prepared.paths(dict, 9, None).into_iter().next()?;
                            if settings.conversion.backend == Backend::Zenz
                                && input.0.iter().any(|run| !run.fixed)
                                && japanese(&prepared.reading)
                            {
                                match evaluate(
                                    &mut *evaluator,
                                    &prepared.reading,
                                    &left,
                                    "",
                                    &best.text,
                                ) {
                                    Ok(evaluation) => {
                                        if let Some(prefix) = evaluation.correction {
                                            if let Some(fixed) = prepared
                                                .paths(dict, 2, Some(&prefix))
                                                .into_iter()
                                                .next()
                                            {
                                                best = fixed;
                                            }
                                        }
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
                left,
                right,
            } => {
                let prepared = source
                    .as_ref()
                    .map(|input| restructure::Prepared::new(input, settings.dictionary.as_ref()));
                let mut ranked: Vec<_> = candidates
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(i, s)| (s, i, f64::NEG_INFINITY))
                    .collect();
                if settings.conversion.backend == Backend::Zenz && japanese(&reading) {
                    // Re-evaluate full candidate strings, including EOS. This does not
                    // mutate the displayed neighbours or any manually selected span.
                    for entry in &mut ranked {
                        if !current() {
                            break;
                        }
                        match evaluate(&mut *evaluator, &reading, &left, &right, &entry.0) {
                            Ok(evaluation) => entry.2 = evaluation.score,
                            Err(error) => {
                                warning = Some(error);
                                break;
                            }
                        }
                    }
                    if warning.is_none() && current() {
                        ranked.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.1.cmp(&b.1)));
                        // Unlike N-best reranking alone, a prefix repair can discover
                        // a dictionary path that was not in the original nine choices.
                        if let (Some(dict), Some(first)) =
                            (settings.dictionary.as_ref(), ranked.first())
                        {
                            let mut draft = first.0.clone();
                            for _ in 0..settings.conversion.inference_limit {
                                if !current() {
                                    break;
                                }
                                match evaluate(&mut *evaluator, &reading, &left, &right, &draft) {
                                    Ok(Evaluation {
                                        correction: Some(prefix),
                                        ..
                                    }) => {
                                        let path = prepared.as_ref().map_or_else(
                                            || search::with_prefix(dict, &reading, &prefix),
                                            |input| {
                                                input
                                                    .paths(dict, 2, Some(&prefix))
                                                    .into_iter()
                                                    .next()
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
                                    Ok(_) => break,
                                    Err(error) => {
                                        warning = Some(error);
                                        break;
                                    }
                                }
                            }
                            if draft != first.0 {
                                ranked.insert(0, (draft, 0, 0.0));
                            }
                        }
                    }
                }
                let mut result = Vec::new();
                for (text, _, _) in ranked {
                    if !result.contains(&text) && result.len() < 9 {
                        result.push(text);
                    }
                }
                if candidates.contains(&reading) && !result.contains(&reading) {
                    if result.len() == 9 {
                        result.pop();
                    }
                    result.push(reading);
                }
                Reply::Focus(result)
            }
        };
        let mut state = mailbox.lock().expect("mailbox");
        state.running = false;
        if state.revision == revision {
            state.result = Some((reply, warning));
        }
    }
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
