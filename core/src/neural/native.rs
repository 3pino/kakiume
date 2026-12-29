//! zenz-v3 GGUF inference using the pinned llama.cpp tokenizer and CPU backend.
//! No downloads, network, input logging, or free-form generated output.
use super::*;
use llama_cpp_2::context::{params::LlamaContextParams, LlamaContext};
use llama_cpp_2::gguf::GgufContext;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::{
    params::{kv_overrides::ParamOverrideValue, LlamaModelParams},
    LlamaModel,
};
use llama_cpp_2::token::LlamaToken;
use std::num::NonZeroU32;

const CONTEXT: usize = 512;
static BACKEND: OnceLock<Result<LlamaBackend, String>> = OnceLock::new();

// The model could not be used: `class` is for the log, which takes no error messages.
fn give_up(
    settings: &Settings,
    receiver: mpsc::Receiver<Weak<Mutex<Mailbox>>>,
    status: &Mutex<Status>,
    class: &'static str,
    error: String,
) {
    lock(status).model = class;
    diag::conversion(diag::Level::Error, &format!("model {class} v={VERSION}"));
    run_queue(settings, receiver, Box::new(Unavailable(error)), status);
}

pub(super) fn run(
    settings: Arc<Settings>,
    receiver: mpsc::Receiver<Weak<Mutex<Mailbox>>>,
    status: &Mutex<Status>,
) {
    if settings.conversion.backend == Backend::Dictionary {
        lock(status).model = "off";
        run_queue(
            &settings,
            receiver,
            Box::new(Unavailable(String::new())),
            status,
        );
        return;
    }
    lock(status).model = "loading";
    diag::conversion(diag::Level::Info, &format!("model loading v={VERSION}"));
    let started = Instant::now();
    let load = || -> Result<_, (&'static str, String)> {
        let path = &crate::layout::current_model(&settings.conversion.model);
        if !path.is_file() {
            return Err((
                "unavailable:not_found",
                format!(
                    "zenz model not found: {}; using dictionary conversion",
                    path.display()
                ),
            ));
        }
        let failed = |error: String| ("unavailable:load_failed", error);
        let backend = BACKEND
            .get_or_init(|| {
                let mut backend = LlamaBackend::init().map_err(|error| error.to_string())?;
                backend.void_logs();
                Ok(backend)
            })
            .as_ref()
            .map_err(|error| failed(error.clone()))?;
        let params = LlamaModelParams::default().with_n_gpu_layers(settings.conversion.gpu_layers);
        let mut params = Box::pin(params);
        let metadata = GgufContext::from_file(path)
            .ok_or_else(|| failed("invalid zenz GGUF metadata".into()))?;
        let key = metadata.find_key("tokenizer.ggml.pre");
        // azooKey's llama.cpp fork maps this name to the same GPT-2 BPE
        // regex. Upstream does not know the alias. Override only this exact
        // metadata value, without rewriting the file or changing token IDs.
        if key >= 0
            && metadata.kv_type(key) == 8
            && metadata.val_str(key) == Some("gpt2-small-japanese-char")
        {
            let mut alias = [0; 128];
            for (dest, source) in alias.iter_mut().zip(b"gpt-2") {
                *dest = *source as std::ffi::c_char;
            }
            params
                .as_mut()
                .append_kv_override(c"tokenizer.ggml.pre", ParamOverrideValue::Str(alias));
        }
        let model = LlamaModel::load_from_file(backend, path, params.as_ref().get_ref())
            .map_err(|error| failed(error.to_string()))?;
        Ok((backend, model))
    };
    let loaded = catch_unwind(AssertUnwindSafe(load)).unwrap_or_else(|_| {
        Err((
            "unavailable:load_panicked",
            "zenz model loading panicked; using dictionary conversion".into(),
        ))
    });
    let (backend, model) = match loaded {
        Ok(loaded) => loaded,
        Err((class, error)) => {
            give_up(&settings, receiver, status, class, error);
            return;
        }
    };
    let params = LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(CONTEXT as u32))
        .with_n_batch(CONTEXT as u32)
        .with_n_ubatch(CONTEXT as u32)
        .with_n_threads(settings.conversion.threads)
        .with_n_threads_batch(settings.conversion.threads);
    match model.new_context(backend, params) {
        Ok(context) => {
            lock(status).model = "ready";
            let ms = started.elapsed().as_millis();
            diag::conversion(
                diag::Level::Info,
                &format!("model ready ms={ms} v={VERSION}"),
            );
            run_queue(
                &settings,
                receiver,
                Box::new(Native {
                    model: &model,
                    context,
                }),
                status,
            )
        }
        Err(error) => give_up(
            &settings,
            receiver,
            status,
            "unavailable:context_failed",
            error.to_string(),
        ),
    };
}

fn context_text(text: &str, tail: bool) -> String {
    let chars: Vec<_> = text
        .chars()
        .filter(|ch| !('\u{ee00}'..='\u{ee07}').contains(ch) && !matches!(*ch, '\0' | '\n' | '\r'))
        .map(|ch| if ch == ' ' { '\u{3000}' } else { ch })
        .collect();
    if tail {
        chars[chars.len().saturating_sub(128)..].iter().collect()
    } else {
        chars.iter().take(128).collect()
    }
}
fn prompt(reading: &str, left: &str, right: &str) -> String {
    let mut prompt = String::new();
    if !left.is_empty() {
        prompt.push('\u{ee02}');
        prompt.push_str(&context_text(left, true));
    }
    if !right.is_empty() {
        prompt.push('\u{ee07}');
        prompt.push_str(&context_text(right, false));
    }
    prompt.push('\u{ee00}');
    prompt.extend(reading.chars().map(|ch| {
        if ('ぁ'..='ゖ').contains(&ch) || ('ゝ'..='ゞ').contains(&ch) {
            char::from_u32(ch as u32 + 0x60).unwrap()
        } else {
            ch
        }
    }));
    prompt.push('\u{ee01}');
    prompt
}

struct Native<'a> {
    model: &'a LlamaModel,
    context: LlamaContext<'a>,
}
impl Evaluator for Native<'_> {
    fn evaluate(
        &mut self,
        reading: &str,
        left: &str,
        right: &str,
        text: &str,
    ) -> Result<Evaluation, String> {
        let vocab = self.model.vocab();
        let prompt = prompt(reading, left, right);
        // zenz GPT-2 uses no BOS. Tokenize output separately to keep its boundary
        // exact; never interpret text supplied by the user as tokenizer controls.
        let prompt = prompt.replace(' ', "\u{3000}").replace(['\n', '\r'], "");
        let input = vocab.tokenize(prompt.as_bytes(), false, false);
        // Match zenz's training preprocessing without changing the UI surface.
        // A non-injective normalization cannot safely supply a byte-prefix repair.
        let normalized = text.replace(' ', "\u{3000}").replace(['\n', '\r'], "");
        let repairable = normalized == text;
        let mut output = vocab.tokenize(normalized.as_bytes(), false, false);
        if input.is_empty() || output.is_empty() || input.len() + output.len() + 1 > CONTEXT {
            return Err("zenz context limit exceeded; using dictionary conversion".into());
        }
        if vocab.detokenize(&output, false, false) != normalized.as_bytes() {
            return Err("zenz tokenizer does not round-trip output".into());
        }
        let eos = vocab.eos();
        if eos.0 < 0 {
            return Err("zenz model has no EOS token".into());
        }
        output.push(eos);
        self.context.clear_kv_cache();
        let mut batch = LlamaBatch::new(CONTEXT, 1);
        for (position, &token) in input
            .iter()
            .chain(output[..output.len() - 1].iter())
            .enumerate()
        {
            batch
                .add(token, position as i32, &[0], position + 1 >= input.len())
                .map_err(|error| error.to_string())?;
        }
        self.context
            .decode(&mut batch)
            .map_err(|error| error.to_string())?;
        // Under teacher forcing every position is conditioned on the draft, so
        // all disagreements come from this one decode. The caller takes the first
        // that learned history does not veto; its prefix is the repaired draft.
        // get_logits_ith indexes batch positions, not the compact output rows.
        let mut disagreements = Vec::new();
        let mut start = 0;
        for (index, &expected) in output.iter().enumerate() {
            let logits = self
                .context
                .get_logits_ith((input.len() - 1 + index) as i32);
            let expected_index = expected.0 as usize;
            let (best, &max) = logits
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .ok_or("empty zenz logits")?;
            if !max.is_finite() || expected.0 < 0 || expected_index >= logits.len() {
                return Err("invalid zenz logits".into());
            }
            let end = if index + 1 < output.len() {
                vocab.detokenize(&output[..=index], false, false).len()
            } else {
                normalized.len()
            };
            if best != expected_index {
                let token = LlamaToken(best as i32);
                // An EOS disagreement cannot be represented by a prefix alone.
                // Do not silently truncate the reading or invent a completion.
                if !repairable || vocab.is_eog(token) || vocab.is_control(token) {
                    break;
                }
                let mut prefix = vocab.detokenize(&output[..index], false, false);
                prefix.extend(vocab.token_to_piece(token, false, None));
                if prefix.is_empty() {
                    break;
                }
                disagreements.push(Disagreement {
                    span: start..end.max(start),
                    margin: max - logits[expected_index],
                    prefix,
                });
            }
            start = end;
        }
        Ok(Evaluation { disagreements })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn v3_2_prompt_is_katakana_and_context_markers_are_not_injected() {
        assert_eq!(
            prompt("かな", "左\u{ee00}", "右"),
            "\u{ee02}左\u{ee07}右\u{ee00}カナ\u{ee01}"
        );
    }
}
