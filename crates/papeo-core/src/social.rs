//! Destinos explícitos para contas de site. O comando jamais aceita URLs
//! arbitrárias do frontend nem usa identificação por sufixo de domínio.
use crate::{Service, ServiceKind};
use serde::Deserialize;
use std::sync::OnceLock;

pub const DISCORD_DM: &str = "https://discord.com/channels/@me";

#[derive(Deserialize)]
struct Network {
    url: String,
    name: String,
}

fn catalog() -> &'static [Network] {
    static CATALOG: OnceLock<Vec<Network>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../../src/lib/social.json"))
            .expect("catálogo de redes")
    })
}

pub fn default_name(url: &str) -> Option<&'static str> {
    catalog()
        .iter()
        .find(|n| n.url == url)
        .map(|n| n.name.as_str())
}

pub fn is_channel(url: &str) -> bool {
    let Some((server, channel)) = url
        .strip_prefix("https://discord.com/channels/")
        .and_then(|s| s.split_once('/'))
    else {
        return false;
    };
    let number = |s: &str| {
        (1..=20).contains(&s.len()) && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit())
    };
    (server == "@me" || number(server)) && number(channel)
}

pub fn destination<'a>(service: &'a Service, channel: Option<&'a str>) -> Option<&'a str> {
    match (service.kind, channel) {
        (ServiceKind::Custom, None) if default_name(&service.url).is_some() => Some(&service.url),
        (ServiceKind::Discord, path)
            if matches!(service.url.as_str(), DISCORD_DM | "https://discord.com/app") =>
        {
            match path {
                Some(url) if is_channel(url) => Some(url),
                None => Some(DISCORD_DM),
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_sessions_are_independent_and_targets_are_exact() {
        for n in catalog() {
            let create = || Service::new(ServiceKind::Custom, None, Some(n.url.clone())).unwrap();
            let mut a = create();
            let b = create();
            assert_ne!(a.id, b.id);
            assert_ne!(a.session, b.session);
            assert_eq!(a.name, n.name);
            assert_eq!(destination(&a, None), Some(n.url.as_str()));
            assert_eq!(
                destination(&a, Some("https://discord.com/channels/@me/12")),
                None
            );
            a.url.push_str("?next=out");
            assert_eq!(destination(&a, None), None);
            assert!(!a.kind.supports_chat());
        }
    }

    #[test]
    fn existing_discord_opens_dm_or_one_specific_channel() {
        let mut service = Service::new(ServiceKind::Discord, None, None).unwrap();
        for home in [DISCORD_DM, "https://discord.com/app"] {
            service.url = home.to_string();
            assert_eq!(destination(&service, None), Some(DISCORD_DM));
            for valid in [
                "https://discord.com/channels/@me/99",
                "https://discord.com/channels/1/2",
            ] {
                assert_eq!(destination(&service, Some(valid)), Some(valid));
            }
            for invalid in [
                "https://discord.com.evil/channels/1/2",
                "https://discord.com/channels/@me/1?x",
                "https://discord.com/channels/../1",
                "https://discord.com/channels/1/2/3",
                "http://discord.com/channels/1/2",
            ] {
                assert!(destination(&service, Some(invalid)).is_none());
            }
        }
        service.url = "https://example.org/".into();
        assert!(destination(&service, None).is_none());
    }
}
