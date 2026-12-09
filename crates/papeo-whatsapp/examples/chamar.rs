//! Teste de chamada de voz nativa (spec 53, ideia B): vincula pelo QR (ou
//! usa a pasta já vinculada) e
//!
//! - `ouvir`: só mostra os eventos de chamada (chegando, perdida, atendida
//!   ou recusada em outro aparelho), sem atender (base da ideia A);
//! - `ligar <número>`: liga com voz pelo microfone e alto-falante padrão;
//! - `atender`: atende com voz a próxima chamada de voz individual.
//!
//! ```text
//! cargo run -p papeo-whatsapp --example chamar --features chamadas --release -- <pasta> ouvir
//! cargo run -p papeo-whatsapp --example chamar --features chamadas --release -- <pasta> ligar 5511987654321
//! cargo run -p papeo-whatsapp --example chamar --features chamadas --release -- <pasta> atender
//! ```
//!
//! `--telefone 5511987654321` vincula por código em vez do QR. Use fone de
//! ouvido: a biblioteca não cancela eco. Ctrl+C desliga (e sai). Ao terminar,
//! desvincule o "Papeo" no celular e apague a pasta. Nada de mensagem
//! aparece; dos números, só os 4 últimos dígitos.

#![allow(clippy::print_stdout, clippy::print_stderr)]

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use papeo_whatsapp::{qr, Options, Session, WaEvent};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use whatsapp_rust::prelude::*;
use whatsapp_rust::voip::CallHandle;
use whatsapp_rust::wacore::types::call::{CallAction, IncomingCall};
use whatsapp_rust::wacore::types::events::{ChannelEventHandler, Event};

/// Formato da biblioteca: 16 kHz, mono, i16, 960 amostras (60 ms) por bloco.
const RATE: f64 = 16_000.0;
const FRAME: usize = 960;
/// Fila do alto-falante: no máximo 400 ms (o resto é atraso).
const PLAY_MAX: usize = 6_400;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "uso: chamar <pasta> ouvir|atender|ligar <número> [--telefone 5511987654321]";
    let (Some(dir), Some(mode)) = (args.first(), args.get(1)) else {
        eprintln!("{usage}");
        std::process::exit(2);
    };
    let target = match mode.as_str() {
        "ouvir" | "atender" => None,
        "ligar" => match args.get(2).and_then(|n| papeo_whatsapp::phone_digits(n)) {
            Some(n) => Some(n),
            None => {
                eprintln!("{usage}");
                std::process::exit(2);
            }
        },
        _ => {
            eprintln!("{usage}");
            std::process::exit(2);
        }
    };
    let pair_phone = args
        .iter()
        .position(|a| a == "--telefone")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| papeo_whatsapp::phone_digits(p));

    let online = Arc::new(AtomicBool::new(false));
    let ready = Arc::new(Notify::new());
    let (on, r) = (online.clone(), ready.clone());
    let sink: papeo_whatsapp::Sink = Arc::new(move |e: WaEvent| match e {
        WaEvent::Qr(code) => {
            println!(
                "\nEscaneie no celular: WhatsApp > Aparelhos conectados > Conectar aparelho\n"
            );
            println!("{}", qr::text(&code).unwrap_or(code));
        }
        WaEvent::PairCode(code) => println!("\nCódigo para digitar no celular: {code}\n"),
        WaEvent::PairTimeout => println!("Os QR acabaram sem vincular; rode de novo."),
        WaEvent::Paired { .. } => println!("Vinculado."),
        WaEvent::Connected => {
            println!("Conectado.");
            on.store(true, Ordering::SeqCst);
            r.notify_waiters();
        }
        WaEvent::Disconnected => {
            println!("Desconectado (reconecta sozinho).");
            on.store(false, Ordering::SeqCst);
        }
        WaEvent::LoggedOut => println!("Desvinculado pelo celular."),
        _ => {}
    });

    let session = match Session::start(
        Options {
            dir: dir.into(),
            pair_phone,
            history_per_chat: 50,
        },
        sink,
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Não abriu a sessão: {e}");
            std::process::exit(1);
        }
    };
    let client = session.client().clone();
    let (handler, events) = ChannelEventHandler::new();
    let _subscription = client.subscribe_handler(handler);

    while !online.load(Ordering::SeqCst) {
        tokio::select! {
            _ = ready.notified() => {}
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            _ = tokio::signal::ctrl_c() => { session.stop().await; return; }
        }
    }

    let call = match (mode.as_str(), target) {
        ("ligar", Some(number)) => place(&session, &client, &number).await,
        ("atender", _) => answer(&client, &events).await,
        _ => {
            println!("Ouvindo as chamadas (Ctrl+C sai).");
            loop {
                tokio::select! {
                    e = events.recv() => match e {
                        Ok(e) => { describe(&e); }
                        Err(_) => break,
                    },
                    _ = tokio::signal::ctrl_c() => break,
                }
            }
            None
        }
    };
    if let Some((handle, audio)) = call {
        follow(&handle, &events).await;
        drop(audio);
    }
    session.stop().await;
}

/// Liga para o número com voz.
async fn place(
    session: &Session,
    client: &Arc<Client>,
    number: &str,
) -> Option<(CallHandle, Audio)> {
    match session.on_whatsapp(number).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            println!("O número {} não tem WhatsApp.", mask(number));
            return None;
        }
        Err(e) => {
            println!("Não deu para conferir o número: {e}");
            return None;
        }
    }
    let audio = Audio::open()?;
    let jid = Jid::pn(number);
    println!("Ligando para {}…", mask(number));
    let started = Instant::now();
    match client
        .voip()
        .call(&jid)
        .audio(audio.mic.clone(), audio.speaker.clone())
        .start()
        .await
    {
        Ok(handle) => {
            println!("Chamando ({} ms).", started.elapsed().as_millis());
            Some((handle, audio))
        }
        Err(e) => {
            println!("A chamada não começou: {e:?}");
            None
        }
    }
}

/// Espera a próxima chamada de voz individual e atende com voz.
async fn answer(
    client: &Arc<Client>,
    events: &async_channel::Receiver<Arc<Event>>,
) -> Option<(CallHandle, Audio)> {
    println!("Esperando uma chamada de voz (Ctrl+C sai).");
    loop {
        let event = tokio::select! {
            e = events.recv() => e.ok()?,
            _ = tokio::signal::ctrl_c() => return None,
        };
        describe(&event);
        let Event::IncomingCall(incoming) = &*event else {
            continue;
        };
        if !rings(incoming) {
            continue;
        }
        let audio = Audio::open()?;
        let started = Instant::now();
        return match client
            .voip()
            .accept(incoming)
            .audio(audio.mic.clone(), audio.speaker.clone())
            .start()
            .await
        {
            Ok(handle) => {
                println!("Atendida ({} ms).", started.elapsed().as_millis());
                Some((handle, audio))
            }
            Err(e) => {
                println!("Não atendeu: {e:?}");
                None
            }
        };
    }
}

/// Chamada de voz individual tocando agora (não a fila de quando estava
/// desconectado).
fn rings(incoming: &IncomingCall) -> bool {
    matches!(
        &incoming.action,
        CallAction::Offer {
            is_video: false,
            group_jid: None,
            ..
        }
    ) && !incoming.offline
}

/// Acompanha a chamada até terminar (ou Ctrl+C, que desliga).
async fn follow(handle: &CallHandle, events: &async_channel::Receiver<Arc<Event>>) {
    let mut media = handle.take_events();
    let started = Instant::now();
    let mut connected = false;
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    loop {
        tokio::select! {
            _ = handle.wait_ended() => {
                println!("A chamada terminou ({} s).", started.elapsed().as_secs());
                break;
            }
            _ = tokio::signal::ctrl_c() => {
                let end = handle.terminate().await;
                println!("Desligada: {}", short(&format!("{end:?}")));
                break;
            }
            e = async {
                match media.as_mut() {
                    Some(m) => m.recv().await.ok(),
                    None => std::future::pending().await,
                }
            } => match e {
                Some(e) => println!("  mídia: {}", short(&format!("{e:?}"))),
                None => media = None,
            },
            e = events.recv() => if let Ok(e) = e { describe(&e); },
            _ = tick.tick() => {
                let now = handle.media_connected();
                if now != connected {
                    connected = now;
                    println!("  áudio {}", if now { "conectado" } else { "ainda não conectado" });
                }
                println!("  fase: {:?}", handle.phase());
            }
        }
    }
    println!(
        "Estatísticas: {}",
        short(&format!("{:?}", handle.media_stats()))
    );
}

/// Mostra um evento de chamada, sem nome e com só o fim do número.
fn describe(event: &Event) {
    match event {
        Event::IncomingCall(c) => {
            let (kind, extra) = match &c.action {
                CallAction::Offer {
                    is_video,
                    group_jid,
                    caller_pn,
                    ..
                } => (
                    if *is_video { "vídeo" } else { "voz" },
                    format!(
                        "{}{} de {}",
                        if group_jid.is_some() { " em grupo" } else { "" },
                        if c.offline {
                            " (de quando estava desconectado)"
                        } else {
                            ""
                        },
                        caller_pn
                            .as_ref()
                            .map_or_else(|| "contato".into(), |j| mask(&j.user)),
                    ),
                ),
                CallAction::OfferNotice {
                    is_video, is_group, ..
                } => (
                    if *is_video { "vídeo" } else { "voz" },
                    format!(" (aviso{})", if *is_group { ", grupo" } else { "" }),
                ),
                other => {
                    println!("  sinal: {}", action_name(other));
                    return;
                }
            };
            println!("Chamada de {kind}{extra}.");
        }
        Event::MissedCall(m) => println!("Chamada perdida ({:?}).", m.reason),
        Event::CallEndedElsewhere(e) => {
            println!("Resolvida em outro aparelho ({:?}).", e.outcome)
        }
        _ => {}
    }
}

/// Só o nome do sinal (sem identificadores).
fn action_name(action: &CallAction) -> String {
    let text = format!("{action:?}");
    text.split([' ', '{', '(']).next().unwrap_or("?").to_owned()
}

fn mask(digits: &str) -> String {
    let n = digits.chars().count();
    let tail: String = digits.chars().skip(n.saturating_sub(4)).collect();
    format!("…{tail}")
}

/// Texto de diagnóstico curto e sem endereços: toda sequência de 6 ou mais
/// dígitos (número, LID) fica só com os 4 últimos.
fn short(text: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() {
            run.push(c);
            continue;
        }
        if run.len() >= 6 {
            out.push_str(&mask(&run));
        } else {
            out.push_str(&run);
        }
        run.clear();
        out.push(c);
    }
    out.pop();
    if out.chars().count() <= 240 {
        return out;
    }
    let mut cut: String = out.chars().take(240).collect();
    cut.push('…');
    cut
}

/// Microfone e alto-falante padrão ligados aos canais da chamada. Fechar
/// (soltar) para o som.
struct Audio {
    mic: async_channel::Receiver<Vec<i16>>,
    speaker: async_channel::Sender<Vec<i16>>,
    _input: cpal::Stream,
    _output: cpal::Stream,
    _player: tokio::task::JoinHandle<()>,
}

impl Audio {
    fn open() -> Option<Audio> {
        match Audio::try_open() {
            Ok(a) => Some(a),
            Err(e) => {
                println!("Sem áudio: {e}");
                None
            }
        }
    }

    fn try_open() -> Result<Audio, String> {
        let host = cpal::default_host();
        let input = host.default_input_device().ok_or("sem microfone")?;
        let output = host.default_output_device().ok_or("sem alto-falante")?;
        // Poucos blocos na fila: o que sobra vira atraso (o mais velho sai).
        let (mic_tx, mic) = async_channel::bounded::<Vec<i16>>(3);
        let (speaker, speaker_rx) = async_channel::bounded::<Vec<i16>>(8);
        let queue = Arc::new(Mutex::new(VecDeque::<i16>::new()));
        let q = queue.clone();
        let player = tokio::spawn(async move {
            while let Ok(frame) = speaker_rx.recv().await {
                let mut q = q.lock().unwrap_or_else(|p| p.into_inner());
                q.extend(frame);
                while q.len() > PLAY_MAX {
                    q.pop_front();
                }
            }
        });
        let input_stream = mic_stream(&input, mic_tx)?;
        let output_stream = speaker_stream(&output, queue)?;
        input_stream.play().map_err(|e| e.to_string())?;
        output_stream.play().map_err(|e| e.to_string())?;
        println!(
            "Áudio: microfone {} · alto-falante {}",
            input.name().unwrap_or_default(),
            output.name().unwrap_or_default()
        );
        Ok(Audio {
            mic,
            speaker,
            _input: input_stream,
            _output: output_stream,
            _player: player,
        })
    }
}

fn mic_stream(
    device: &cpal::Device,
    tx: async_channel::Sender<Vec<i16>>,
) -> Result<cpal::Stream, String> {
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    match supported.sample_format() {
        SampleFormat::F32 => build_mic::<f32>(device, &config, tx),
        SampleFormat::I16 => build_mic::<i16>(device, &config, tx),
        SampleFormat::U16 => build_mic::<u16>(device, &config, tx),
        other => Err(format!("formato do microfone não suportado: {other:?}")),
    }
}

/// Mistura os canais, desce para 16 kHz pela média de cada janela e manda
/// blocos de 960 amostras.
fn build_mic<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    tx: async_channel::Sender<Vec<i16>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let step = f64::from(config.sample_rate.0) / RATE;
    let (mut pos, mut sum, mut count) = (0.0_f64, 0.0_f32, 0_u32);
    let mut frame = Vec::with_capacity(FRAME);
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                for chunk in data.chunks(channels) {
                    let mono = chunk.iter().map(|s| s.to_sample::<f32>()).sum::<f32>()
                        / chunk.len() as f32;
                    sum += mono;
                    count += 1;
                    pos += 1.0;
                    if pos >= step {
                        pos -= step;
                        let v = (sum / count as f32).clamp(-1.0, 1.0);
                        (sum, count) = (0.0, 0);
                        frame.push((v * f32::from(i16::MAX)) as i16);
                        if frame.len() == FRAME {
                            let _ = tx.force_send(std::mem::replace(
                                &mut frame,
                                Vec::with_capacity(FRAME),
                            ));
                        }
                    }
                }
            },
            |e| eprintln!("microfone: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

fn speaker_stream(
    device: &cpal::Device,
    queue: Arc<Mutex<VecDeque<i16>>>,
) -> Result<cpal::Stream, String> {
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    match supported.sample_format() {
        SampleFormat::F32 => build_speaker::<f32>(device, &config, queue),
        SampleFormat::I16 => build_speaker::<i16>(device, &config, queue),
        SampleFormat::U16 => build_speaker::<u16>(device, &config, queue),
        other => Err(format!("formato do alto-falante não suportado: {other:?}")),
    }
}

/// Sobe de 16 kHz para a taxa do aparelho por interpolação linear; sem som
/// na fila, silêncio.
fn build_speaker<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    queue: Arc<Mutex<VecDeque<i16>>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels.max(1));
    let step = RATE / f64::from(config.sample_rate.0);
    let (mut frac, mut cur, mut next) = (0.0_f64, 0.0_f32, 0.0_f32);
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let mut q = queue.lock().unwrap_or_else(|p| p.into_inner());
                for chunk in data.chunks_mut(channels) {
                    let v = cur + (next - cur) * frac as f32;
                    frac += step;
                    while frac >= 1.0 {
                        frac -= 1.0;
                        cur = next;
                        next = q
                            .pop_front()
                            .map_or(0.0, |s| f32::from(s) / f32::from(i16::MAX));
                    }
                    let out = T::from_sample(v);
                    for s in chunk.iter_mut() {
                        *s = out;
                    }
                }
            },
            |e| eprintln!("alto-falante: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}
