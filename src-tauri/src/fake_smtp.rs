//! Servidor SMTP falso, para os testes de envio e para o autoteste do app.
//!
//! Aceita quantas conexões vierem (uma thread por conexão, todas com o mesmo
//! estado). Onde ele falha é escolhido por `Fail` e pode mudar no meio do
//! teste (`set_fail`). Cada comando recebido vai para o `log`; o corpo
//! inteiro do `DATA` vai para `received`.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Onde o servidor falso falha.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Fail {
    Nothing,
    /// Fecha logo depois de aceitar, sem saudação.
    Greeting,
    /// 535 no AUTH.
    Auth,
    /// Cai no meio da transação, ao receber o `MAIL FROM`.
    AtMail,
    /// 550 no RCPT.
    Rcpt,
    /// Recebe o corpo inteiro e fecha sem responder.
    AfterData,
    /// Recebe o corpo e não responde (o cliente esgota o tempo).
    SilentAfterData,
    /// 451 depois do corpo.
    TransientAfterData,
    /// 550 depois do corpo, citando autenticação (DMARC).
    RejectedAfterData,
}

#[derive(Debug)]
pub(crate) struct SmtpState {
    pub fail: Fail,
    /// Comandos recebidos (e `<corpo>` depois de cada corpo).
    pub log: Vec<String>,
    /// Corpos do `DATA` inteiros, como chegaram (com o ponto final).
    pub received: Vec<Vec<u8>>,
}

pub(crate) struct FakeSmtp {
    addr: SocketAddr,
    state: Arc<Mutex<SmtpState>>,
}

impl FakeSmtp {
    /// Texto simples em `127.0.0.1`, porta livre.
    pub(crate) fn start(fail: Fail) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        Self::start_with(listener, fail, Some)
    }

    /// Como `start`, mas em `listener` e passando cada conexão por `wrap`
    /// (por exemplo, um aceite TLS) na thread da própria conexão; `None`
    /// descarta a conexão.
    pub(crate) fn start_with<S, F>(listener: TcpListener, fail: Fail, wrap: F) -> Self
    where
        F: Fn(TcpStream) -> Option<S> + Send + Sync + 'static,
        S: Read + Write + Send + 'static,
    {
        let state = Arc::new(Mutex::new(SmtpState {
            fail,
            log: Vec::new(),
            received: Vec::new(),
        }));
        let addr = listener.local_addr().unwrap();
        let shared = state.clone();
        let wrap = Arc::new(wrap);
        // A thread fica esperando conexões até o fim do processo.
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let state = shared.clone();
                let wrap = wrap.clone();
                std::thread::spawn(move || {
                    if let Some(stream) = wrap(stream) {
                        serve(stream, &state);
                    }
                });
            }
        });
        Self { addr, state }
    }

    pub(crate) fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, SmtpState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Vale a partir do próximo comando recebido.
    pub(crate) fn set_fail(&self, fail: Fail) {
        self.state().fail = fail;
    }
}

fn lock(state: &Mutex<SmtpState>) -> MutexGuard<'_, SmtpState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn serve<S: Read + Write>(stream: S, state: &Mutex<SmtpState>) {
    if lock(state).fail == Fail::Greeting {
        return;
    }
    let mut reader = BufReader::new(stream);
    if send(&mut reader, b"220 smtp falso\r\n").is_err() {
        return;
    }
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let cmd = line.trim_end().to_owned();
        let upper = cmd.to_ascii_uppercase();
        let fail = {
            let mut s = lock(state);
            s.log.push(cmd);
            s.fail
        };
        let reply: &[u8] = if upper.starts_with("EHLO") {
            b"250-smtp falso\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME\r\n"
        } else if upper.starts_with("AUTH") {
            if fail == Fail::Auth {
                b"535 5.7.8 credenciais recusadas\r\n"
            } else {
                b"235 ok\r\n"
            }
        } else if upper.starts_with("MAIL") {
            if fail == Fail::AtMail {
                return;
            }
            b"250 ok\r\n"
        } else if upper.starts_with("RCPT") {
            if fail == Fail::Rcpt {
                b"550 5.1.1 destinatario inexistente\r\n"
            } else {
                b"250 ok\r\n"
            }
        } else if upper == "DATA" {
            if send(&mut reader, b"354 manda\r\n").is_err() {
                return;
            }
            // Corpo até a linha com o ponto.
            let mut body = Vec::new();
            loop {
                let start = body.len();
                if reader.read_until(b'\n', &mut body).unwrap_or(0) == 0 {
                    return;
                }
                if &body[start..] == b".\r\n" {
                    break;
                }
            }
            {
                let mut s = lock(state);
                s.received.push(body);
                s.log.push("<corpo>".into());
            }
            match fail {
                Fail::AfterData => return,
                Fail::SilentAfterData => {
                    std::thread::sleep(Duration::from_secs(3));
                    return;
                }
                Fail::TransientAfterData => b"451 4.3.0 tente depois\r\n",
                Fail::RejectedAfterData => b"550 5.7.1 message not authenticated (ref 535)\r\n",
                _ => b"250 2.0.0 aceito\r\n",
            }
        } else if upper == "QUIT" {
            let _ = send(&mut reader, b"221 tchau\r\n");
            return;
        } else {
            b"500 comando desconhecido\r\n"
        };
        if send(&mut reader, reply).is_err() {
            return;
        }
    }
}

fn send<S: Read + Write>(reader: &mut BufReader<S>, bytes: &[u8]) -> std::io::Result<()> {
    let out = reader.get_mut();
    out.write_all(bytes)?;
    out.flush()
}
