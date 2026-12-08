//! Medição do leitor nativo (spec 52, R6): vincula pelo QR no terminal e
//! mostra a memória do processo a cada 10 s, para comparar com o WhatsApp
//! Web na webview.
//!
//! ```text
//! cargo run -p papeo-whatsapp --example medir --release -- <pasta>
//! cargo run -p papeo-whatsapp --example medir --release -- <pasta> --telefone 5511987654321
//! ```
//!
//! A pasta guarda as chaves (rode de novo com a mesma pasta para medir já
//! vinculado). Desvincule o "Papeo" no celular ao terminar e apague a pasta.
//! Nada do conteúdo das mensagens aparece: só contagens.

#![allow(clippy::print_stdout, clippy::print_stderr)]

use papeo_whatsapp::{qr, Options, Session, WaEvent};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(dir) = args.first().filter(|a| !a.starts_with("--")) else {
        eprintln!("uso: medir <pasta> [--telefone 5511987654321]");
        std::process::exit(2);
    };
    let pair_phone = args
        .iter()
        .position(|a| a == "--telefone")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| papeo_whatsapp::phone_digits(p));

    let messages = Arc::new(AtomicUsize::new(0));
    let chats = Arc::new(AtomicUsize::new(0));
    let (m, c) = (messages.clone(), chats.clone());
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
        WaEvent::Connected => println!("Conectado."),
        WaEvent::Disconnected => println!("Desconectado (reconecta sozinho)."),
        WaEvent::LoggedOut => println!("Desvinculado pelo celular."),
        WaEvent::Message(_) => {
            m.fetch_add(1, Ordering::Relaxed);
        }
        WaEvent::History(h) => {
            c.fetch_add(h.chats.len(), Ordering::Relaxed);
            let n: usize = h.chats.iter().map(|c| c.messages.len()).sum();
            m.fetch_add(n, Ordering::Relaxed);
        }
        WaEvent::ReadElsewhere { .. } | WaEvent::PushName { .. } | WaEvent::Muted { .. } => {}
    });

    let session = match Session::start(
        Options {
            dir: dir.into(),
            pair_phone,
            history_per_chat: 500,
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

    let started = Instant::now();
    let pid = sysinfo::get_current_pid().ok();
    let Ok(mut sys) = sysinfo::System::new() else {
        eprintln!("Sem leitura de memória neste sistema.");
        std::process::exit(1);
    };
    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(10)) => {}
            _ = tokio::signal::ctrl_c() => break,
        }
        if let Some(pid) = pid {
            sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
            if let Some(p) = sys.process(pid) {
                println!(
                    "[{:>5} s] memória: {:.1} MB · conversas do histórico: {} · mensagens: {}",
                    started.elapsed().as_secs(),
                    p.memory() as f64 / 1_048_576.0,
                    chats.load(Ordering::Relaxed),
                    messages.load(Ordering::Relaxed),
                );
            }
        }
    }
    session.stop().await;
}
