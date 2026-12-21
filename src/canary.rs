//! NVIDIA Canary 1B v2 (ONNX, onnx-asr export) – own decoding loop.
//!
//! transcribe-rs 0.3.x builds the decoder prompt without the leading "▁" token that the exporter's
//! reference implementation (onnx-asr) puts in front of `<|startofcontext|>`, and it asks for
//! inverse text normalisation. With the onnx-asr export that makes the decoder drift into loops
//! ("tô, tô, tô, …"). This module follows onnx-asr exactly; only the ONNX sessions come from
//! transcribe-rs.

use ort::session::Session;
use ort::value::{DynValue, Tensor, ValueType};
use std::collections::HashMap;
use std::path::Path;
use transcribe_rs::decode::GreedyDecoder;
use transcribe_rs::onnx::Quantization;
use transcribe_rs::onnx::session::{create_session, resolve_model_path};

pub struct Canary {
    preprocessor: Session,
    encoder: Session,
    decoder: Session,
    to_id: HashMap<String, i64>,
    to_token: HashMap<i64, String>,
    eos: i64,
}

impl Canary {
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        let preprocessor = create_session(&dir.join("nemo128.onnx"))?;
        let encoder = create_session(&resolve_model_path(
            dir,
            "encoder-model",
            &Quantization::Int8,
        ))?;
        let decoder = create_session(&resolve_model_path(
            dir,
            "decoder-model",
            &Quantization::Int8,
        ))?;
        let vocab = std::fs::read_to_string(dir.join("vocab.txt"))?;
        let (mut to_id, mut to_token) = (HashMap::new(), HashMap::new());
        for line in vocab.lines() {
            let line = line.trim_end_matches(['\r', '\n']);
            let Some(i) = line.rfind(' ') else { continue };
            let Ok(id) = line[i + 1..].parse::<i64>() else {
                continue;
            };
            let tok = line[..i].to_string();
            to_id.insert(tok.clone(), id);
            to_token.insert(id, tok);
        }
        let eos = *to_id
            .get("<|endoftext|>")
            .ok_or_else(|| anyhow::anyhow!("vocab.txt has no <|endoftext|>"))?;
        Ok(Self {
            preprocessor,
            encoder,
            decoder,
            to_id,
            to_token,
            eos,
        })
    }

    fn id(&self, tok: &str) -> anyhow::Result<i64> {
        self.to_id.get(tok).copied().ok_or_else(|| {
            anyhow::anyhow!(
                "token {tok} missing in vocab.txt (language not supported by this model?)"
            )
        })
    }

    /// Prompt exactly as onnx-asr builds it: "▁", context, transcript, emotion, source, target, pnc, itn, timestamps, diarize.
    fn prompt(&self, lang: &str) -> anyhow::Result<Vec<i64>> {
        let space = self
            .to_id
            .get("\u{2581}")
            .or_else(|| self.to_id.get(" "))
            .copied()
            .ok_or_else(|| anyhow::anyhow!("no space token in vocab.txt"))?;
        Ok(vec![
            space,
            self.id("<|startofcontext|>")?,
            self.id("<|startoftranscript|>")?,
            self.id("<|emo:undefined|>")?,
            self.id(&format!("<|{lang}|>"))?,
            self.id(&format!("<|{lang}|>"))?,
            self.id("<|pnc|>")?,
            self.id("<|noitn|>")?,
            self.id("<|notimestamp|>")?,
            self.id("<|nodiarize|>")?,
        ])
    }

    /// 16 kHz mono f32 → text.
    pub fn transcribe(&mut self, samples: &[f32], lang: &str) -> anyhow::Result<String> {
        let prompt = self.prompt(lang)?;
        let n = samples.len() as i64;

        let waveforms = Tensor::from_array((vec![1i64, n], samples.to_vec().into_boxed_slice()))?;
        let lens = Tensor::from_array((vec![1i64], vec![n].into_boxed_slice()))?;
        let mut pre = self
            .preprocessor
            .run(ort::inputs!["waveforms" => waveforms, "waveforms_lens" => lens])?;
        let features = pre
            .remove("features")
            .ok_or_else(|| anyhow::anyhow!("preprocessor: no features"))?;
        let features_lens = pre
            .remove("features_lens")
            .ok_or_else(|| anyhow::anyhow!("preprocessor: no features_lens"))?;

        let mut enc = self
            .encoder
            .run(ort::inputs!["audio_signal" => features, "length" => features_lens])?;
        let emb = enc
            .remove("encoder_embeddings")
            .ok_or_else(|| anyhow::anyhow!("encoder: no encoder_embeddings"))?;
        let mask = enc
            .remove("encoder_mask")
            .ok_or_else(|| anyhow::anyhow!("encoder: no encoder_mask"))?;

        let (layers, hidden) = mems_shape(&self.decoder)?;
        // Empty key/value cache; ort refuses a zero-sized tensor built from a raw buffer, an ndarray is fine.
        let mut mems: DynValue =
            Tensor::from_array(ndarray::Array4::<f32>::zeros((layers, 1, 0, hidden)))?.into_dyn();

        let mut greedy = GreedyDecoder::new(self.eos);
        let mut tokens = prompt.clone();
        let mut step = 0;
        while tokens.len() < 1024 {
            let ids = if step == 0 {
                tokens.clone()
            } else {
                vec![*tokens.last().unwrap()]
            };
            let ids = Tensor::from_array((vec![1i64, ids.len() as i64], ids.into_boxed_slice()))?;
            let mut out = self.decoder.run(ort::inputs![
                "input_ids" => ids,
                "encoder_embeddings" => &emb,
                "encoder_mask" => &mask,
                "decoder_mems" => mems
            ])?;
            let last = {
                let (shape, data) = out["logits"].try_extract_tensor::<f32>()?;
                let (seq, vocab) = (shape[1] as usize, shape[2] as usize);
                data[(seq - 1) * vocab..seq * vocab].to_vec()
            };
            let Some(next) = greedy.next_token(&last) else {
                break;
            };
            tokens.push(next);
            mems = out
                .remove("decoder_hidden_states")
                .ok_or_else(|| anyhow::anyhow!("decoder: no decoder_hidden_states"))?;
            step += 1;
        }

        let text: String = tokens[prompt.len()..]
            .iter()
            .filter_map(|id| self.to_token.get(id))
            .filter(|t| !t.starts_with("<|"))
            .map(|t| t.replace('\u{2581}', " "))
            .collect();
        Ok(text.trim().to_string())
    }
}

fn mems_shape(decoder: &Session) -> anyhow::Result<(usize, usize)> {
    let input = decoder
        .inputs()
        .iter()
        .find(|o| o.name() == "decoder_mems")
        .ok_or_else(|| anyhow::anyhow!("decoder has no decoder_mems input (unsupported export)"))?;
    match input.dtype() {
        ValueType::Tensor { shape, .. } => {
            let d: &[i64] = &shape;
            if d.len() != 4 || d[0] <= 0 || d[3] <= 0 {
                anyhow::bail!("unexpected decoder_mems shape {d:?}");
            }
            Ok((d[0] as usize, d[3] as usize))
        }
        _ => anyhow::bail!("decoder_mems is not a tensor"),
    }
}
