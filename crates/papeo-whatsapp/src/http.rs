//! HTTP do protocolo pelo `reqwest` com o TLS do sistema (spec 52, R3): o
//! mesmo cliente do resto do Papeo, só `https:`, sem seguir
//! redirecionamentos (a biblioteca confere a origem da mídia e não autoriza
//! um destino que não viu) e com teto de bytes na resposta inteira.

use futures_util::{StreamExt, TryStreamExt};
use std::time::Duration;
use whatsapp_rust::async_trait;
use whatsapp_rust::wacore::net::{
    AsyncStreamingHttpResponse, HttpClient, HttpError, HttpRequest, HttpResponse,
};
use whatsapp_rust::wacore::runtime::BoxFuture;

/// Teto de uma resposta lida inteira (as do protocolo são pequenas; a mídia
/// vai pelo caminho em fluxo, com o teto que o Papeo passa ao baixar).
const BODY_MAX: usize = 32 * 1024 * 1024;

#[derive(Clone)]
pub struct ReqwestHttp {
    client: reqwest::Client,
}

impl ReqwestHttp {
    pub fn new() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            // Sem prazo total (mídia grande); cada leitura tem o seu.
            .read_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true)
            .user_agent(concat!("Papeo/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client })
    }

    /// Baixa um arquivo pequeno (foto de perfil) de `https:`, até `max`
    /// bytes.
    pub async fn get_small(&self, url: &str, max: usize) -> Result<Vec<u8>, String> {
        let res = self
            .client
            .get(url)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("HTTP {}", res.status().as_u16()));
        }
        if res.content_length().is_some_and(|n| n > max as u64) {
            return Err("arquivo maior que o limite".into());
        }
        let mut body = Vec::new();
        let mut stream = res.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| e.to_string())?;
            if body.len() + chunk.len() > max {
                return Err("arquivo maior que o limite".into());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    fn build(&self, req: HttpRequest) -> Result<reqwest::RequestBuilder, HttpError> {
        let method = match req.method.as_str() {
            "GET" => reqwest::Method::GET,
            "POST" => reqwest::Method::POST,
            other => {
                return Err(HttpError::adapter(std::io::Error::other(format!(
                    "método HTTP não suportado: {other}"
                ))))
            }
        };
        let mut builder = self.client.request(method, &req.url);
        for (k, v) in &req.headers {
            builder = builder.header(k, v);
        }
        if let Some(body) = req.body {
            builder = builder.body(body);
        }
        Ok(builder)
    }
}

fn net(e: reqwest::Error) -> HttpError {
    if e.is_timeout() {
        HttpError::timeout(e)
    } else {
        HttpError::adapter(e)
    }
}

#[async_trait]
impl HttpClient for ReqwestHttp {
    async fn execute(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let res = self.build(request)?.send().await.map_err(net)?;
        let status = res.status().as_u16();
        let mut body = Vec::new();
        let mut stream = res.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(net)?;
            if body.len() + chunk.len() > BODY_MAX {
                return Err(HttpError::adapter(std::io::Error::other(
                    "resposta maior que o limite",
                )));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(HttpResponse::new(status, body))
    }

    fn supports_async_streaming(&self) -> bool {
        true
    }

    fn execute_async_streaming(
        &self,
        request: HttpRequest,
    ) -> Option<BoxFuture<'_, Result<AsyncStreamingHttpResponse, HttpError>>> {
        let builder = match self.build(request) {
            Ok(b) => b,
            Err(e) => return Some(Box::pin(async move { Err(e) })),
        };
        Some(Box::pin(async move {
            let res = builder.send().await.map_err(net)?;
            let status = res.status().as_u16();
            let body = res
                .bytes_stream()
                .map_err(std::io::Error::other)
                .into_async_read();
            Ok(AsyncStreamingHttpResponse::new(status, Box::pin(body)))
        }))
    }
}
