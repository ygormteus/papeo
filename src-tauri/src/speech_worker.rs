//! Trabalhador da transcrição de áudio (spec 58): o mesmo executável com
//! `--speech-worker`, sem janela nem webview. Um trabalho por processo.
//!
//! Recebe um quadro (o enquadramento é o do leitor de PDF, ver
//! `pdf_worker`): cabeçalho [`Job`] e, na carga, os bytes do áudio. Devolve
//! quadros com cabeçalho [`Reply`]: `audio` (a duração decodificada),
//! `progress` a cada trecho e, no fim, `text` (o texto na carga) ou `error`.
//! `stdout` carrega só quadros. O áudio é dado de fora: o que o derrubar ou
//! o fizer gastar demais não leva o app junto (o app impõe o prazo e o teto
//! de memória). O trabalhador não usa a rede e só abre a pasta do modelo que
//! o app indicou.

use crate::pdf_worker::{read_frame, write_frame};
use papeo_speech::{audio, Engine, Error, Lang, MAX_BYTES, MAX_SECONDS, RATE};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::PathBuf;

/// Primeiro argumento que faz o executável virar este trabalhador.
pub const WORKER_ARG: &str = "--speech-worker";

/// Carga máxima de uma resposta: o texto no limite, em UTF-8.
pub const MAX_REPLY: usize = papeo_speech::MAX_TEXT * 4;

/// O trabalho: a pasta do modelo (já conferido) e o idioma falado.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub dir: PathBuf,
    pub lang: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Reply {
    /// Duração do áudio já decodificado, em segundos. O prazo do app sai
    /// dela (o que o arquivo declara não conta).
    Audio { seconds: u64 },
    /// Trechos transcritos e o total.
    Progress { done: usize, total: usize },
    /// Acabou: o texto vai na carga.
    Text,
    /// Código para o app: `unsupported`, `tooLong`, `corrupt`, `model`,
    /// `engine`.
    Error { code: String },
}

/// O trabalho em si; `send` devolve `false` quando o app não lê mais.
fn work(
    job: &Job,
    bytes: Vec<u8>,
    send: &mut dyn FnMut(&Reply, &[u8]) -> bool,
) -> Result<(), Error> {
    let pcm = audio::decode_any(bytes, MAX_SECONDS * RATE)?;
    send(
        &Reply::Audio {
            seconds: (pcm.len() / RATE) as u64,
        },
        &[],
    );
    let mut engine = Engine::load(&job.dir)?;
    let text = engine.transcribe(&pcm, Lang::from_tag(&job.lang), |done, total| {
        // O app fechou o canal (cancelou ou saiu): não há para quem
        // transcrever o resto.
        if !send(&Reply::Progress { done, total }, &[]) {
            std::process::exit(3);
        }
    })?;
    send(&Reply::Text, text.as_bytes());
    Ok(())
}

/// Laço do trabalhador: devolve o código de saída do processo.
pub fn run() -> i32 {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut input = io::BufReader::new(stdin.lock());
    let mut output = io::BufWriter::new(stdout.lock());
    let (job, bytes) = match read_frame::<_, Job>(&mut input, MAX_BYTES) {
        Ok(Some(frame)) => frame,
        Ok(None) => return 0,
        Err(_) => return 2,
    };
    let mut send = |reply: &Reply, payload: &[u8]| {
        write_frame(&mut output, reply, payload).is_ok() && output.flush().is_ok()
    };
    if let Err(e) = work(&job, bytes, &mut send) {
        let code = e.code().to_string();
        if !send(&Reply::Error { code }, &[]) {
            return 3;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_work(job: &Job, bytes: &[u8]) -> (Result<(), Error>, Vec<Reply>) {
        let mut seen = Vec::new();
        let mut send = |reply: &Reply, _: &[u8]| {
            seen.push(match reply {
                Reply::Audio { seconds } => Reply::Audio { seconds: *seconds },
                Reply::Progress { done, total } => Reply::Progress {
                    done: *done,
                    total: *total,
                },
                Reply::Text => Reply::Text,
                Reply::Error { code } => Reply::Error { code: code.clone() },
            });
            true
        };
        let result = work(job, bytes.to_vec(), &mut send);
        (result, seen)
    }

    fn job() -> Job {
        Job {
            dir: std::env::temp_dir().join("papeo-speech-worker-no-model"),
            lang: "pt-BR".into(),
        }
    }

    #[test]
    fn refuses_what_is_not_audio() {
        let (result, seen) = run_work(&job(), b"ID3\x04 not an ogg file at all");
        assert_eq!(result.err().map(|e| e.code()), Some("unsupported"));
        assert!(seen.is_empty());
    }

    #[test]
    fn reports_the_audio_before_needing_the_model() {
        // Sem modelo na pasta: o áudio é lido e medido, e o erro é do modelo.
        let tone = include_bytes!("../../crates/papeo-speech/tests/data/tom.ogg");
        let (result, seen) = run_work(&job(), tone);
        assert_eq!(result.err().map(|e| e.code()), Some("model"));
        assert_eq!(seen, vec![Reply::Audio { seconds: 1 }]);
    }

    #[test]
    fn other_formats_are_read_by_content() {
        // MP3 (spec 59): decodificado e medido antes de precisar do modelo.
        let tone = include_bytes!("../../crates/papeo-speech/tests/data/tom.mp3");
        let (result, seen) = run_work(&job(), tone);
        assert_eq!(result.err().map(|e| e.code()), Some("model"));
        assert_eq!(seen, vec![Reply::Audio { seconds: 1 }]);
        // O começo parece áudio e o resto não é: recusado, sem cair.
        let (result, seen) = run_work(&job(), b"RIFF\x10\x00\x00\x00WAVEnada aqui");
        assert!(matches!(
            result.err().map(|e| e.code()),
            Some("unsupported" | "corrupt")
        ));
        assert!(seen.is_empty());
    }

    #[test]
    fn replies_travel_as_tagged_json() {
        let json = serde_json::to_string(&Reply::Progress { done: 1, total: 3 }).unwrap();
        assert_eq!(json, r#"{"kind":"progress","done":1,"total":3}"#);
        let back: Reply = serde_json::from_str(r#"{"kind":"error","code":"tooLong"}"#).unwrap();
        assert_eq!(
            back,
            Reply::Error {
                code: "tooLong".into()
            }
        );
        let job: Job = serde_json::from_str(r#"{"dir":"C:/m/base","lang":"en"}"#).unwrap();
        assert_eq!(job.lang, "en");
    }
}
