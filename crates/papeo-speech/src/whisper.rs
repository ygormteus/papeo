//! Whisper pelo `candle`, só com o processador.
//!
//! A decodificação segue o exemplo oficial do `candle` (candle-examples,
//! `whisper/main.rs`, MIT/Apache-2.0): gulosa, sem marcas de tempo, com
//! recuo de temperatura quando a confiança do trecho é baixa. Os filtros de
//! mel (`melfilters.bytes`, 80 faixas) são os do mesmo exemplo, que vieram do
//! Whisper da OpenAI (MIT).

use crate::{chunks, Error};
use candle_core::{Device, IndexOp, Tensor, D};
use candle_nn::ops::softmax;
use candle_nn::VarBuilder;
use candle_transformers::models::whisper::{self as m, audio, model::Whisper, Config};
use std::path::Path;
use tokenizers::Tokenizer;

const MEL_FILTERS: &[u8] = include_bytes!("melfilters.bytes");
/// Faixas de mel dos modelos aceitos (`base` e `small`).
const MEL_BINS: usize = 80;

/// Idioma falado no áudio (R7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Pt,
    En,
}

impl Lang {
    /// Do código da interface (`pt-BR`, `en`…); o que não é inglês é
    /// português.
    pub fn from_tag(tag: &str) -> Lang {
        if tag.to_ascii_lowercase().starts_with("en") {
            Lang::En
        } else {
            Lang::Pt
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Lang::Pt => "pt",
            Lang::En => "en",
        }
    }

    fn token(self) -> &'static str {
        match self {
            Lang::Pt => "<|pt|>",
            Lang::En => "<|en|>",
        }
    }
}

fn engine<E: std::fmt::Display>(e: E) -> Error {
    Error::Engine(e.to_string())
}

fn model<E: std::fmt::Display>(e: E) -> Error {
    Error::Model(e.to_string())
}

/// Sorteio para o recuo de temperatura: semente fixa, o mesmo áudio dá o
/// mesmo texto.
struct Rng(u64);

impl Rng {
    /// Número em [0, 1).
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Índice sorteado com os pesos dados (probabilidades).
    fn pick(&mut self, weights: &[f32]) -> usize {
        let total: f64 = weights.iter().map(|w| f64::from(*w)).sum();
        let mut left = self.next() * total;
        for (i, w) in weights.iter().enumerate() {
            left -= f64::from(*w);
            if left < 0.0 {
                return i;
            }
        }
        weights.len().saturating_sub(1)
    }
}

struct Decoded {
    text: String,
    avg_logprob: f64,
    no_speech_prob: f64,
}

/// O modelo carregado, pronto para transcrever.
pub struct Engine {
    model: Whisper,
    tokenizer: Tokenizer,
    mel_filters: Vec<f32>,
    suppress: Tensor,
    rng: Rng,
    sot: u32,
    transcribe: u32,
    eot: u32,
    no_speech: u32,
    no_timestamps: u32,
}

fn token_id(tokenizer: &Tokenizer, token: &str) -> Result<u32, Error> {
    tokenizer
        .token_to_id(token)
        .ok_or_else(|| Error::Model(format!("no token {token}")))
}

impl Engine {
    /// Abre o modelo da pasta (`config.json`, `tokenizer.json` e
    /// `model.safetensors`, já conferidos por quem baixou).
    pub fn load(dir: &Path) -> Result<Engine, Error> {
        let config = std::fs::read_to_string(dir.join("config.json")).map_err(model)?;
        let config: Config = serde_json::from_str(&config).map_err(model)?;
        if config.num_mel_bins != MEL_BINS {
            return Err(Error::Model(format!("{} mel bins", config.num_mel_bins)));
        }
        let tokenizer = Tokenizer::from_file(dir.join("tokenizer.json")).map_err(model)?;
        let device = Device::Cpu;
        // SAFETY: o arquivo é mapeado só para leitura e fica na pasta de
        // modelos do Papeo, que só troca um modelo por pasta nova (o download
        // escreve numa pasta à parte e a renomeia no fim): ninguém o altera
        // enquanto está mapeado.
        let vars = unsafe {
            VarBuilder::from_mmaped_safetensors(&[dir.join("model.safetensors")], m::DTYPE, &device)
        }
        .map_err(model)?;
        let suppress: Vec<f32> = (0..config.vocab_size as u32)
            .map(|i| {
                if config.suppress_tokens.contains(&i) {
                    f32::NEG_INFINITY
                } else {
                    0.0
                }
            })
            .collect();
        let suppress = Tensor::new(suppress.as_slice(), &device).map_err(model)?;
        let model_ = Whisper::load(&vars, config).map_err(model)?;
        let no_speech = m::NO_SPEECH_TOKENS
            .iter()
            .find_map(|t| tokenizer.token_to_id(t))
            .ok_or_else(|| Error::Model("no no-speech token".into()))?;
        let mel_filters = MEL_FILTERS
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        Ok(Engine {
            sot: token_id(&tokenizer, m::SOT_TOKEN)?,
            transcribe: token_id(&tokenizer, m::TRANSCRIBE_TOKEN)?,
            eot: token_id(&tokenizer, m::EOT_TOKEN)?,
            no_timestamps: token_id(&tokenizer, m::NO_TIMESTAMPS_TOKEN)?,
            no_speech,
            model: model_,
            tokenizer,
            mel_filters,
            suppress,
            rng: Rng(299_792_458),
        })
    }

    /// Transcreve o áudio (mono, 16 kHz). `progress(feitos, total)` é
    /// chamado antes do primeiro trecho e depois de cada um.
    pub fn transcribe(
        &mut self,
        pcm: &[f32],
        lang: Lang,
        mut progress: impl FnMut(usize, usize),
    ) -> Result<String, Error> {
        let lang = token_id(&self.tokenizer, lang.token())?;
        let parts = chunks::split(pcm);
        let mut texts: Vec<String> = Vec::new();
        progress(0, parts.len());
        for (done, (from, to)) in parts.iter().enumerate() {
            let mut part = pcm[*from..*to].to_vec();
            if !part.is_empty() {
                // O modelo recebe sempre 30 s: o resto é silêncio.
                part.resize(m::N_SAMPLES, 0.0);
                let mel = audio::pcm_to_mel(&self.model.config, &part, &self.mel_filters);
                let frames = mel.len() / MEL_BINS;
                let mel = Tensor::from_vec(mel, (1, MEL_BINS, frames), &Device::Cpu)
                    .and_then(|t| t.narrow(2, 0, m::N_FRAMES))
                    .map_err(engine)?;
                let decoded = self.decode_with_fallback(&mel, lang)?;
                let silent = decoded.no_speech_prob > m::NO_SPEECH_THRESHOLD
                    && decoded.avg_logprob < m::LOGPROB_THRESHOLD;
                let text = decoded.text.trim();
                if !silent && !text.is_empty() {
                    texts.push(text.to_string());
                }
            }
            progress(done + 1, parts.len());
        }
        Ok(crate::clamp_text(&texts.join(" ")))
    }

    fn decode_with_fallback(&mut self, mel: &Tensor, lang: u32) -> Result<Decoded, Error> {
        // O codificador roda uma vez por trecho: as tentativas com outra
        // temperatura só repetem o decodificador.
        let features = self.model.encoder.forward(mel, true).map_err(engine)?;
        let last = m::TEMPERATURES.len() - 1;
        let mut failure = None;
        for (i, &temperature) in m::TEMPERATURES.iter().enumerate() {
            match self.decode(&features, lang, temperature) {
                Ok(d) => {
                    let unsure = d.avg_logprob < m::LOGPROB_THRESHOLD;
                    if i == last || !unsure || d.no_speech_prob > m::NO_SPEECH_THRESHOLD {
                        return Ok(d);
                    }
                }
                Err(e) => failure = Some(e),
            }
        }
        Err(failure.unwrap_or_else(|| Error::Engine("no decoding".into())))
    }

    fn decode(&mut self, features: &Tensor, lang: u32, temperature: f64) -> Result<Decoded, Error> {
        self.decode_tokens(features, lang, temperature)
            .map_err(engine)
    }

    fn decode_tokens(
        &mut self,
        features: &Tensor,
        lang: u32,
        temperature: f64,
    ) -> candle_core::Result<Decoded> {
        let max_tokens = self.model.config.max_target_positions;
        let mut sum_logprob = 0f64;
        let mut no_speech_prob = f64::NAN;
        let mut tokens = vec![self.sot, lang, self.transcribe, self.no_timestamps];
        for i in 0..max_tokens / 2 {
            let input = Tensor::new(tokens.as_slice(), features.device())?.unsqueeze(0)?;
            let ys = self.model.decoder.forward(&input, features, i == 0)?;
            if i == 0 {
                let logits = self.model.decoder.final_linear(&ys.i(..1)?)?.i(0)?.i(0)?;
                no_speech_prob = f64::from(
                    softmax(&logits, 0)?
                        .i(self.no_speech as usize)?
                        .to_scalar::<f32>()?,
                );
            }
            let (_, seq_len, _) = ys.dims3()?;
            let logits = self
                .model
                .decoder
                .final_linear(&ys.i((..1, seq_len - 1..))?)?
                .i(0)?
                .i(0)?
                .broadcast_add(&self.suppress)?;
            let probs: Vec<f32> = softmax(&logits, D::Minus1)?.to_vec1()?;
            let next = if temperature > 0.0 {
                let heated: Vec<f32> = softmax(&(&logits / temperature)?, 0)?.to_vec1()?;
                self.rng.pick(&heated)
            } else {
                probs
                    .iter()
                    .enumerate()
                    .max_by(|(_, a), (_, b)| a.total_cmp(b))
                    .map(|(i, _)| i)
                    .unwrap_or(self.eot as usize)
            };
            tokens.push(next as u32);
            if next as u32 == self.eot || tokens.len() > max_tokens {
                break;
            }
            sum_logprob += f64::from(probs[next]).ln();
        }
        let text = self
            .tokenizer
            .decode(&tokens, true)
            .map_err(candle_core::Error::msg)?;
        Ok(Decoded {
            text,
            avg_logprob: sum_logprob / tokens.len() as f64,
            no_speech_prob,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_comes_from_the_interface_tag() {
        assert_eq!(Lang::from_tag("pt-BR"), Lang::Pt);
        assert_eq!(Lang::from_tag("en"), Lang::En);
        assert_eq!(Lang::from_tag("EN-us"), Lang::En);
        assert_eq!(Lang::from_tag(""), Lang::Pt);
        assert_eq!(Lang::En.tag(), "en");
    }

    #[test]
    fn pick_follows_the_weights() {
        let mut rng = Rng(42);
        assert_eq!(rng.pick(&[0.0, 1.0, 0.0]), 1);
        let mut counts = [0usize; 2];
        for _ in 0..2000 {
            counts[rng.pick(&[0.9, 0.1])] += 1;
        }
        assert!(counts[0] > 1650 && counts[1] > 100, "{counts:?}");
    }

    #[test]
    fn a_missing_model_is_a_model_error() {
        let dir = std::env::temp_dir().join("papeo-speech-no-model");
        assert_eq!(Engine::load(&dir).err().map(|e| e.code()), Some("model"));
    }

    #[test]
    fn mel_filters_have_the_expected_shape() {
        // 80 faixas × 201 frequências, em f32.
        assert_eq!(MEL_FILTERS.len(), MEL_BINS * 201 * 4);
    }
}
