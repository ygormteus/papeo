//! Transcreve arquivos Ogg/Opus pelo terminal e diz quanto tempo levou: para
//! medir o motor numa máquina sem abrir o app (spec 58).
//!
//! `cargo run --release -p papeo-speech --example transcrever -- <pasta do modelo> [pt|en] <áudio.ogg>...`

use papeo_speech::{audio, ogg, Engine, Lang, MAX_SECONDS, RATE};
use std::path::Path;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((dir, rest)) = args.split_first() else {
        eprintln!("uso: transcrever <pasta do modelo> [pt|en] <audio.ogg>...");
        std::process::exit(2);
    };
    let (lang, files) = match rest.split_first() {
        Some((tag, files)) if tag == "pt" || tag == "en" => (Lang::from_tag(tag), files),
        _ => (Lang::Pt, rest),
    };
    let start = Instant::now();
    let mut engine = match Engine::load(Path::new(dir)) {
        Ok(engine) => engine,
        Err(e) => {
            eprintln!("modelo: {e}");
            std::process::exit(1);
        }
    };
    println!("modelo carregado em {:.2} s", start.elapsed().as_secs_f64());
    for file in files {
        let start = Instant::now();
        let text = std::fs::read(file)
            .map_err(|e| e.to_string())
            .and_then(|bytes| ogg::read(&bytes).map_err(|e| e.to_string()))
            .and_then(|stream| {
                audio::decode(&stream, MAX_SECONDS * RATE).map_err(|e| e.to_string())
            })
            .and_then(|pcm| {
                let decoded = start.elapsed().as_secs_f64();
                let seconds = pcm.len() as f64 / RATE as f64;
                let text = engine
                    .transcribe(&pcm, lang, |_, _| {})
                    .map_err(|e| e.to_string())?;
                let total = start.elapsed().as_secs_f64();
                println!(
                    "{file}: {seconds:.1} s de áudio, {decoded:.2} s para decodificar, {total:.2} s no total ({:.2} × a duração)",
                    total / seconds
                );
                Ok(text)
            });
        match text {
            Ok(text) => println!("{text}\n"),
            Err(e) => println!("{file}: {e}\n"),
        }
    }
}
