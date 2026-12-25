// Injetado nas webviews dos serviços antes do código do site.
// Troca a API de Notification do navegador por uma que pede ao Papeo uma
// notificação nativa e envia um sinal de vida periódico. O site só alcança
// os comandos `service_notify` e `service_status`.
(() => {
  if (window.__papeoNotifications) return;
  window.__papeoNotifications = true;

  const invoke = (cmd, args) => {
    try {
      window.__TAURI_INTERNALS__?.invoke(cmd, args)?.catch?.(() => {});
    } catch (_) {
      /* sem IPC: ignora em silêncio */
    }
  };

  // Links externos: o Papeo nega janelas novas e manda o endereço para o
  // navegador padrão (ou para a prévia). Dois jeitos de os sites fugirem disso:
  // - abrir uma janela em branco e só depois definir o endereço: o Papeo veria
  //   só "about:blank". Aqui a janela em branco é de mentira e, quando o site
  //   define o endereço, a abertura vai com ele;
  // - o WhatsApp cancela o clique no link e clica num link invisível, que
  //   também sai cancelado no Papeo: nenhuma janela é pedida. Clique num link
  //   externo que termina cancelado sem nada aberto: o Papeo abre o link.
  const nativeOpen = window.open;
  let lastOpen = { url: "", at: 0 };
  const openUrl = (url) => {
    lastOpen = { url: String(url), at: Date.now() };
    return nativeOpen.call(window, String(url), "_blank", "noopener");
  };
  const isBlank = (url) => url === undefined || url === null || String(url) === "" || String(url) === "about:blank";
  window.open = function (url, target, features) {
    if (typeof nativeOpen !== "function") return null;
    if (!isBlank(url)) {
      lastOpen = { url: String(url), at: Date.now() };
      return nativeOpen.call(window, url, target, features);
    }
    let sent = false;
    const go = (next) => {
      if (sent || isBlank(next)) return;
      sent = true;
      openUrl(next);
    };
    const loc = { assign: go, replace: go, reload() {}, toString: () => "about:blank" };
    Object.defineProperty(loc, "href", { get: () => "about:blank", set: go });
    const popup = {
      opener: null,
      closed: false,
      focus() {},
      blur() {},
      close() {
        popup.closed = true;
      },
      postMessage() {},
      document: { title: "", write() {}, writeln() {}, open() {}, close() {} },
    };
    Object.defineProperty(popup, "location", { get: () => loc, set: go });
    return popup;
  };

  // Links que o próprio site trata (abrir conversa, convite de grupo/canal).
  const INTERNAL_HOSTS = /(^|\.)(whatsapp\.com|whatsapp\.net|wa\.me|t\.me|telegram\.me|telegram\.org|discord\.gg|discord\.com|discordapp\.com)$/i;
  const externalLink = (e) => {
    const a = e.target?.closest?.("a[href]");
    if (!a || (a.target || "").toLowerCase() !== "_blank") return null;
    let url;
    try {
      url = new URL(a.href, location.href);
    } catch (_) {
      return null;
    }
    if (!/^https?:$/.test(url.protocol) || url.origin === location.origin || INTERNAL_HOSTS.test(url.hostname)) return null;
    return url.href;
  };
  window.addEventListener(
    "click",
    (e) => {
      const href = e.button === 0 ? externalLink(e) : null;
      if (!href) return;
      // Depois de o clique passar por todos (o site pode cancelá-lo).
      setTimeout(() => {
        if (!e.defaultPrevented) return; // segue o caminho normal (janela nova)
        // O clique invisível do site pode vir segundos depois do da pessoa.
        const recent = Date.now() - lastOpen.at < (e.isTrusted ? 2000 : 10000);
        if (lastOpen.url === href && recent) return;
        openUrl(href);
      }, 0);
    },
    true,
  );

  // Site conhecido: o domínio, ou o tipo de webmail (o Roundcube roda no
  // domínio de cada provedor, então é reconhecido pela própria página).
  // Outlook na web: pessoal e Microsoft 365 (domínios antigos e o novo).
  const OUTLOOK_HOSTS = ["outlook.live.com", "outlook.office.com", "outlook.office365.com", "outlook.cloud.microsoft"];
  const site = () => {
    const host = location.hostname;
    if (host === "mail.google.com") return "gmail";
    if (OUTLOOK_HOSTS.includes(host)) return "outlook";
    if (window.rcmail || document.querySelector("#rcmloginuser")) return "roundcube";
    // Nextcloud (Talk, spec 26) roda no servidor de cada um: toda página dele
    // traz o token no <head>.
    if (document.head?.hasAttribute("data-requesttoken")) return "nextcloud";
    return host;
  };
  // Mensageiros em que o Papeo abre conversas e responde pela página: a
  // chave das tabelas de seletores abaixo. Slack e Teams (spec 43) usam o
  // mesmo fluxo, mas só depois de medir os seletores em conta real
  // (WKWebView e WebView2): até lá ficam desligados aqui e em
  // `papeo_core::SLACK_TEAMS_MEASURED` (ligar os dois juntos).
  const SITE_REPLY_READY = { slack: false, teams: false };
  const TEAMS_HOSTS = ["teams.microsoft.com", "teams.live.com", "teams.cloud.microsoft"];
  const messengerHost = () => {
    const host = location.hostname;
    if (host === "web.whatsapp.com" || host === "web.telegram.org") return host;
    const key = host === "app.slack.com" ? "slack" : TEAMS_HOSTS.includes(host) ? "teams" : null;
    return key && SITE_REPLY_READY[key] ? key : null;
  };
  const visible = (el) => Boolean(el && el.getClientRects?.().length);
  const firstVisible = (sel, root = document) => [...root.querySelectorAll(sel)].find(visible) || null;

  // Tela de login/QR visível = sessão desconectada (só sites conhecidos).
  const MICROSOFT_LOGIN = ["login.live.com", "login.microsoftonline.com"];
  const LOGGED_OUT_SELECTORS = {
    "web.whatsapp.com": '[data-ref] canvas, canvas[aria-label*="QR" i], canvas[aria-label*="scan" i]',
    "web.telegram.org": "#auth-qr-form, #auth-phone-number-form, #auth-code-form, #auth-password-form",
    "discord.com": '[class*="authBox"]',
    roundcube: "#rcmloginuser",
    // Páginas de visitante do Nextcloud (login, segundo fator).
    nextcloud: "#body-login",
  };
  const loggedOut = () => {
    // Gmail desconectado cai nas páginas de login do Google.
    if (location.hostname === "accounts.google.com") {
      return /^\/(v\d\/)?(signin|ServiceLogin|AccountChooser)/i.test(location.pathname || "");
    }
    // Outlook e Teams desconectados caem no login da Microsoft.
    if (MICROSOFT_LOGIN.includes(location.hostname)) return true;
    // Slack desconectado: páginas de entrar do slack.com (e do espaço).
    const host = location.hostname;
    if (host === "slack.com" || host.endsWith(".slack.com")) {
      const path = location.pathname || "/";
      if (/^\/(signin|sign_in|sign_in_with_password|workspace-signin|get-started|ssb\/signin|checkcookie)(\/|$)/i.test(path)) {
        return true;
      }
      // Raiz do espaço de trabalho mostrando o formulário de entrar.
      return path === "/" && Boolean(document.querySelector('form[action*="signin" i], input[type="password"]'));
    }
    const selector = LOGGED_OUT_SELECTORS[site()];
    return Boolean(selector && document.querySelector(selector));
  };

  // Caixas de e-mail: o assunto do e-mail aberto faz as vezes da conversa
  // ("" = nenhum aberto) e a página informa as não lidas da caixa de entrada.
  const clean = (text) => String(text || "").replace(/\s+/g, " ").trim().slice(0, 200);
  const roundcubeSubject = () => {
    const own = firstVisible("h2.subject");
    if (own) return own;
    try {
      const frame = document.querySelector("#messagecontframe");
      // Escondido (tela estreita), o quadro ainda guarda o último e-mail.
      const doc = visible(frame) ? frame.contentDocument : null;
      return doc?.querySelector("h2.subject") || null;
    } catch (_) {
      return null; // quadro de outro domínio
    }
  };
  const MAIL_SUBJECT = {
    gmail: () => firstVisible("h2.hP"),
    // Login do Google (Gmail desconectado): nenhum e-mail aberto.
    "accounts.google.com": () => null,
    // Outlook: título do e-mail no painel de leitura.
    outlook: () =>
      firstVisible(
        '#ReadingPaneContainerId [role="heading"], [aria-label="Reading Pane" i] [role="heading"], [aria-label="Painel de Leitura" i] [role="heading"]',
      ),
    "login.live.com": () => null,
    "login.microsoftonline.com": () => null,
    roundcube: roundcubeSubject,
  };
  // Número com separador de milhar ("1.234", "1 234"); sem número: undefined.
  const digits = (text) => {
    const m = String(text || "").match(/\d[\d.,\u00a0\u202f ]*/);
    return m ? Number(m[0].replace(/\D/g, "")) || 0 : undefined;
  };
  const MAIL_UNREAD = {
    gmail: () => {
      const inbox = document.querySelector('a[href$="#inbox"]');
      if (!inbox) return undefined;
      // Item da caixa de entrada reconhecido: sem o número, nenhuma não lida.
      const item = inbox.closest?.(".aim");
      if (item) return digits(item.querySelector(".bsU")?.textContent) ?? 0;
      // Estrutura desconhecida: só com o número no rótulo; senão vale o título.
      return digits(inbox.getAttribute("aria-label"));
    },
    // Outlook: o número ao lado da Caixa de Entrada, na lista de pastas
    // (o título da aba não traz contador). Sem a pasta: vale o título.
    outlook: () => {
      const inbox =
        document.querySelector('[role="treeitem"][data-folder-name="inbox" i]') ||
        [...document.querySelectorAll('[role="treeitem"]')].find((el) =>
          /^(inbox|caixa de entrada)\b/i.test(el.getAttribute("title") || el.textContent?.trim() || ""),
        );
      if (!inbox) return undefined;
      return digits(inbox.textContent) ?? digits(inbox.getAttribute("aria-label")) ?? 0;
    },
    // Nextcloud Talk: soma dos números das conversas na lista. Fora do Talk
    // ou sem a lista: vale o título.
    nextcloud: () => {
      if (!/\/(apps\/spreed|call)\b/.test(location.pathname || "")) return undefined;
      const list = document.querySelector(".left-sidebar, ul.conversations, [class*='conversations-list']");
      if (!list) return undefined;
      let total = 0;
      for (const bubble of list.querySelectorAll(".counter-bubble__counter")) total += digits(bubble.textContent) ?? 0;
      return total;
    },
    roundcube: () => {
      const rc = window.rcmail;
      if (!rc || rc.env?.task !== "mail") return undefined;
      const known = rc.env.unread_counts?.INBOX;
      if (typeof known === "number") return known;
      return digits(document.querySelector("#mailboxlist li.inbox .unreadcount")?.textContent) ?? 0;
    },
  };
  const pageUnread = () => {
    try {
      const n = MAIL_UNREAD[site()]?.();
      return Number.isFinite(n) && n >= 0 ? Math.min(Math.floor(n), 999999) : undefined;
    } catch (_) {
      return undefined;
    }
  };

  // Chamada, microfone/câmera, tela compartilhada ou áudio/vídeo com som:
  // o Papeo não recarrega o serviço para liberar memória enquanto isso.
  const captures = new Set();
  const media = navigator.mediaDevices;
  // Mensagens de voz do WhatsApp, conforme a escolha nas Configurações
  // (`window.__papeoVoice`, vindo do Papeo), só no pedido de microfone que vem
  // logo após tocar no botão de gravar do rodapé da conversa (chamadas e
  // vídeo nunca mudam):
  // - "instant" (padrão): no WebKit (macOS), sem cancelamento de eco. Com ele,
  //   o WebKit liga o processamento de voz do sistema, que leva ~1 s para
  //   começar e entrega silêncio até lá. No Windows, fica o padrão do sistema;
  // - "enhanced": microfone cru tratado pelo Papeo (`voice_enhance.js`);
  // - "clean": o padrão do navegador (no macOS, a redução do sistema).
  // Em todos, o microfone já abre no toque do botão (ver `warm`).
  const webkit = !/Chrome|Chromium|Edg\//.test(navigator.userAgent || "");
  const voiceMode = () => (["enhanced", "clean"].includes(window.__papeoVoice) ? window.__papeoVoice : "instant");
  let voicePress = 0;
  const isVoiceButton = (target) => {
    const button = target?.closest?.('button, [role="button"]');
    if (!button?.closest?.("footer")) return false;
    const label = button.getAttribute?.("aria-label") || "";
    const icon = button.querySelector?.("[data-icon]")?.getAttribute?.("data-icon") || "";
    if (/chamada|call|llamada|silenciar|mute|desativar|ativar som|unmute/i.test(label)) return false;
    return /ptt|mic/i.test(icon) || /voz|voice|áudio|audio/i.test(label);
  };
  const withAudio = (constraints, extra) => {
    const audio = typeof constraints?.audio === "object" ? constraints.audio : {};
    return { ...constraints, audio: { ...audio, ...extra } };
  };
  // Pedido de microfone de cada modo: o "instantâneo" (`plain`, também o
  // reserva da limpeza) e o que vai de fato (`ask`).
  const voiceRequest = (constraints, mode) => {
    const plain = webkit && mode !== "clean" ? withAudio(constraints, { echoCancellation: false }) : constraints;
    const enhanced = mode === "enhanced" && typeof window.__papeoEnhanceVoice === "function";
    const ask = enhanced
      ? withAudio(constraints, { echoCancellation: false, noiseSuppression: false, autoGainControl: false })
      : plain;
    return { plain, ask, enhanced };
  };
  const stopAll = (stream) => {
    for (const t of stream?.getTracks?.() ?? []) t.stop();
  };
  const getUserMedia = media && typeof media.getUserMedia === "function" ? media.getUserMedia.bind(media) : null;
  // Microfone aberto já no toque do botão: o Mac leva ~0,1 s para ligá-lo e o
  // WhatsApp só pede depois do clique. O pedido do WhatsApp recebe este
  // microfone; sem pedido em 3 s, ele é fechado.
  let warm = null;
  const dropWarm = () => {
    const w = warm;
    warm = null;
    w?.stream.then(stopAll, () => {});
  };
  if (location.hostname === "web.whatsapp.com") {
    document.addEventListener(
      "pointerdown",
      (e) => {
        // Em chamada, nada muda (nem o microfone aberto no toque).
        if (!isVoiceButton(e.target) || inCall()) {
          // Tocou em outra coisa: o toque anterior no botão de gravar não vale mais.
          voicePress = 0;
          dropWarm();
          return;
        }
        voicePress = Date.now();
        const mode = voiceMode();
        // Prepara a limpeza enquanto o microfone abre.
        if (mode === "enhanced") window.__papeoVoiceWarmup?.();
        if (!getUserMedia) return;
        dropWarm();
        const { ask } = voiceRequest({ audio: true }, mode);
        const stream = getUserMedia(ask);
        stream.catch(() => {});
        const w = { stream, mode };
        warm = w;
        setTimeout(() => warm === w && dropWarm(), 3000);
      },
      true,
    );
  }
  // Microfones entregues para mensagens de voz (já tratados pelo Papeo).
  const voiceStreams = new Set();
  const live = (stream) => stream.getTracks().some((t) => t.readyState === "live");
  // Microfone aberto que não é de mensagem de voz: uma chamada em andamento.
  const inCall = () => {
    for (const stream of captures) {
      if (!voiceStreams.has(stream) && live(stream)) return true;
    }
    return false;
  };
  // Antes de uma chamada pegar o microfone, nada do Papeo fica aberto: o
  // microfone sem cancelamento de eco e o áudio a 48 kHz da limpeza dividem o
  // mesmo aparelho com a chamada no WebKit e a deixam com chiado e eco.
  const releaseVoice = () => {
    voicePress = 0;
    dropWarm();
    for (const stream of voiceStreams) {
      stopAll(stream);
      voiceStreams.delete(stream);
      captures.delete(stream);
    }
    window.__papeoVoiceRelease?.();
  };
  // Pedido de mensagem de voz (só áudio, logo após o toque, sem chamada em
  // andamento): consome o toque.
  const isVoiceNote = (constraints) => {
    if (!voicePress || Date.now() - voicePress > 3000) return false;
    if (!constraints || constraints.video || !constraints.audio) return false;
    voicePress = 0;
    return !inCall();
  };
  // O microfone aberto no toque serve se é o mesmo modo, está vivo e é o
  // aparelho pedido (`deviceId` exato).
  const claimWarm = async (constraints, mode) => {
    const w = warm;
    warm = null;
    if (!w) return null;
    const stream = await w.stream.catch(() => null);
    const track = stream?.getAudioTracks?.()[0];
    const wanted = constraints.audio?.deviceId;
    const exact = typeof wanted === "object" ? wanted?.exact : wanted;
    const device = track?.getSettings?.().deviceId;
    const fits =
      w.mode === mode && track?.readyState === "live" && (!exact || [exact].flat().includes(device));
    if (fits) return stream;
    stopAll(stream);
    return null;
  };
  for (const name of ["getUserMedia", "getDisplayMedia"]) {
    if (!media || typeof media[name] !== "function") continue;
    const original = media[name].bind(media);
    media[name] = async (...args) => {
      if (name !== "getUserMedia" || !isVoiceNote(args[0])) {
        if (name === "getUserMedia" && args[0]?.audio) releaseVoice();
        const stream = await original(...args);
        captures.add(stream);
        return stream;
      }
      const mode = voiceMode();
      const { plain, ask, enhanced } = voiceRequest(args[0], mode);
      let stream = (await claimWarm(args[0], mode)) ?? (await original(ask, ...args.slice(1)));
      if (enhanced) {
        const raw = stream;
        stream = await window.__papeoEnhanceVoice(raw).catch(() => raw);
        // Sem limpeza, o microfone cru (sem nenhum tratamento) não serve:
        // pede de novo como na gravação instantânea.
        if (stream === raw) {
          stopAll(raw);
          stream = await original(plain, ...args.slice(1));
        }
      }
      voiceStreams.add(stream);
      captures.add(stream);
      return stream;
    };
  }
  // Também os elementos fora da página (`new Audio()`).
  const players = new Set();
  const Media = window.HTMLMediaElement;
  if (Media && typeof Media.prototype.play === "function") {
    const play = Media.prototype.play;
    Media.prototype.play = function (...args) {
      players.add(this);
      return play.apply(this, args);
    };
  }
  // Vídeo mudo em loop (GIF, figurinha) não conta.
  const audible = (m) => m.paused === false && m.ended === false && !m.muted && m.volume > 0;
  const mediaActive = () => {
    try {
      for (const stream of captures) {
        if (stream.getTracks().some((t) => t.readyState === "live")) return true;
        captures.delete(stream);
      }
      for (const m of players) {
        if (audible(m)) return true;
        if (m.paused !== false || m.ended) players.delete(m);
      }
      return Array.from(document.querySelectorAll("audio, video")).some(audible);
    } catch (_) {
      return false;
    }
  };

  // Áudio parado não segura o alto-falante (spec 12, R8). No WebKit, um
  // `AudioContext` rodando mantém a saída de áudio do sistema aberta mesmo em
  // silêncio: o `coreaudiod` gasta CPU e o Mac não entra em repouso. Sem som
  // em andamento por `AUDIO_IDLE`, o Papeo suspende o contexto e o religa no
  // próximo som. Som em andamento: fonte tocando, elemento de mídia tocando,
  // fluxo vivo (microfone, gravação) ou processamento próprio (AudioWorklet,
  // ScriptProcessor: chamadas e a limpeza de voz, que nunca são suspensas).
  // Contexto que o próprio site suspendeu fica como está.
  const AUDIO_IDLE = 5000;
  const RealAudioContext = window.AudioContext || window.webkitAudioContext;
  if (typeof RealAudioContext === "function" && RealAudioContext.prototype) {
    const Ctx = RealAudioContext.prototype;
    const realSuspend = Ctx.suspend;
    const realResume = Ctx.resume;
    const audioState = new WeakMap();
    // Contextos abertos, para conferir todos quando a página some de vista.
    const contexts = new Set();
    const track = (ctx) => {
      if (!(ctx instanceof RealAudioContext)) return null;
      let s = audioState.get(ctx);
      if (!s) {
        // `ours`: suspenso pelo Papeo; `wanted`: som pedido depois disso,
        // religar até o contexto voltar a rodar.
        s = { playing: 0, own: false, elements: new Set(), streams: new Set(), timer: 0, ours: false, wanted: false };
        audioState.set(ctx, s);
        contexts.add(ctx);
        try {
          ctx.addEventListener("statechange", () => {
            if (ctx.state === "closed") {
              clearTimeout(s.timer);
              contexts.delete(ctx);
              return;
            }
            if (ctx.state === "running") {
              s.ours = false;
              s.wanted = false;
            } else if (ctx.state === "suspended" && s.wanted && busy(s)) {
              // Som pedido enquanto a suspensão do Papeo terminava: religa.
              realResume.call(ctx).catch(() => {});
              return;
            }
            idleCheck(ctx);
          });
        } catch (_) {
          /* sem eventos: confere só no fim de cada som */
        }
      }
      return s;
    };
    const liveStream = (stream) => stream?.getTracks?.().some((t) => t.readyState === "live");
    const busy = (s) =>
      s.playing > 0 ||
      s.own ||
      [...s.elements].some((m) => m.paused === false && !m.ended) ||
      [...s.streams].some(liveStream);
    const pause = (ctx, s) => {
      s.ours = true;
      realSuspend.call(ctx).catch(() => (s.ours = false));
    };
    // Recomeça a contagem: suspende depois de `AUDIO_IDLE` sem som; com som,
    // confere de novo depois. Fora de vista, suspende já: o WebKit congela os
    // temporizadores de uma webview oculta (as contas que não estão na tela),
    // e a contagem nunca terminaria.
    const idleCheck = (ctx) => {
      const s = audioState.get(ctx);
      if (!s) return;
      clearTimeout(s.timer);
      s.timer = 0;
      if (ctx.state !== "running" || s.own) return;
      if (document.visibilityState === "hidden" && !busy(s)) return pause(ctx, s);
      s.timer = setTimeout(() => {
        s.timer = 0;
        if (ctx.state !== "running") return;
        if (busy(s)) return idleCheck(ctx);
        pause(ctx, s);
      }, AUDIO_IDLE);
    };
    document.addEventListener("visibilitychange", () => {
      for (const ctx of contexts) idleCheck(ctx);
    });
    // Vai tocar: religa o que o Papeo suspendeu. Com a suspensão ainda em
    // curso, `wanted` religa quando ela terminar (ver `statechange`).
    const wake = (ctx) => {
      const s = track(ctx);
      if (!s) return;
      if (s.ours) {
        s.wanted = true;
        realResume.call(ctx).catch(() => {});
      }
      idleCheck(ctx);
    };
    // O site suspendeu ou religou por conta própria: a decisão é dele.
    Ctx.suspend = function (...args) {
      const s = audioState.get(this);
      if (s) {
        s.ours = false;
        s.wanted = false;
        clearTimeout(s.timer);
        s.timer = 0;
      }
      return realSuspend.apply(this, args);
    };
    Ctx.resume = function (...args) {
      const s = audioState.get(this);
      if (s) {
        s.ours = false;
        s.wanted = false;
      }
      return realResume.apply(this, args);
    };
    // Construtores observados por `Proxy`: `instanceof`, protótipo e
    // `toString` continuam os do navegador.
    const observe = (name, after) => {
      const Real = window[name];
      if (typeof Real !== "function") return;
      try {
        window[name] = new Proxy(Real, {
          construct(target, args, newTarget) {
            const obj = Reflect.construct(target, args, newTarget);
            try {
              after(obj, args);
            } catch (_) {
              /* a contagem nunca impede o site de criar o objeto */
            }
            return obj;
          },
        });
      } catch (_) {
        /* fica o original */
      }
    };
    // Contextos criados pelo site entram na contagem desde o início.
    const created = (ctx) => {
      track(ctx);
      idleCheck(ctx);
    };
    const prefixed = window.webkitAudioContext;
    if (window.AudioContext === RealAudioContext) {
      observe("AudioContext", created);
      if (prefixed === RealAudioContext) window.webkitAudioContext = window.AudioContext;
    } else {
      observe("webkitAudioContext", created);
    }
    // A limpeza de voz (`voice_enhance.js`) marca o seu contexto logo ao
    // criar: o microfone pode demorar mais que `AUDIO_IDLE` para abrir.
    window.__papeoAudioKeep = (ctx) => {
      const s = track(ctx);
      if (!s) return;
      s.own = true;
      clearTimeout(s.timer);
      s.timer = 0;
    };

    // `start` de cada tipo de fonte (o `AudioBufferSourceNode` tem o seu).
    const started = (node) => {
      const ctx = node.context;
      const s = track(ctx);
      if (!s) return;
      s.playing++;
      let done = false;
      node.addEventListener("ended", () => {
        if (done) return;
        done = true;
        s.playing = Math.max(0, s.playing - 1);
        idleCheck(ctx);
      });
      wake(ctx);
    };
    for (const name of ["AudioScheduledSourceNode", "AudioBufferSourceNode", "OscillatorNode", "ConstantSourceNode"]) {
      const proto = window[name]?.prototype;
      if (!proto || !Object.prototype.hasOwnProperty.call(proto, "start")) continue;
      const start = proto.start;
      if (typeof start !== "function") continue;
      proto.start = function (...args) {
        const result = start.apply(this, args);
        try {
          started(this);
        } catch (_) {
          /* a contagem nunca impede o som */
        }
        return result;
      };
    }
    // Nós ligados a mídia ou a processamento próprio, criados por método ou
    // por `new`.
    const note = (ctx, node, kind) => {
      const s = track(ctx);
      if (!s) return;
      if (kind === "element" && node?.mediaElement) {
        const el = node.mediaElement;
        s.elements.add(el);
        el.addEventListener?.("play", () => wake(ctx));
        el.addEventListener?.("pause", () => idleCheck(ctx));
        el.addEventListener?.("ended", () => idleCheck(ctx));
      }
      if (kind === "stream" && node?.mediaStream) s.streams.add(node.mediaStream);
      if (kind === "dest" && node?.stream) s.streams.add(node.stream);
      if (kind === "own") {
        s.own = true;
        clearTimeout(s.timer);
        s.timer = 0;
        if (s.ours) realResume.call(ctx).catch(() => {});
      } else {
        wake(ctx);
      }
    };
    // No próprio `AudioContext.prototype` (lê também o herdado do
    // `BaseAudioContext`): o `OfflineAudioContext` fica de fora.
    for (const [method, kind] of [
      ["createMediaElementSource", "element"],
      ["createMediaStreamSource", "stream"],
      ["createMediaStreamDestination", "dest"],
      ["createScriptProcessor", "own"],
      ["createMediaStreamTrackSource", "own"],
    ]) {
      const real = Ctx[method];
      if (typeof real !== "function") continue;
      Ctx[method] = function (...args) {
        const node = real.apply(this, args);
        try {
          note(this, node, kind);
        } catch (_) {
          /* a contagem nunca impede o site de criar o nó */
        }
        return node;
      };
    }
    for (const [name, kind] of [
      ["MediaElementAudioSourceNode", "element"],
      ["MediaStreamAudioSourceNode", "stream"],
      ["MediaStreamAudioDestinationNode", "dest"],
      ["AudioWorkletNode", "own"],
      ["MediaStreamTrackAudioSourceNode", "own"],
    ]) {
      observe(name, (node, [ctx]) => note(ctx, node, kind));
    }
  }

  // Conversa aberta (nome no cabeçalho), para o painel do contato no
  // Papeo. Só nos mensageiros conhecidos; "" = nenhuma conversa aberta.
  const currentChat = () => {
    const mail = MAIL_SUBJECT[site()];
    if (mail) {
      try {
        const el = mail();
        return el ? clean(el.getAttribute("title") || el.textContent) : "";
      } catch (_) {
        return undefined;
      }
    }
    const sel = CHAT_HEADER[messengerHost()];
    if (!sel) return undefined;
    try {
      const el = document.querySelector(sel);
      if (!el) return "";
      return (el.getAttribute("title") || el.textContent || "").replace(/\s+/g, " ").trim().slice(0, 200);
    } catch (_) {
      return undefined;
    }
  };
  let lastChat;

  // Sinal de vida: se o serviço visível parar de enviar, o Papeo oferece recarregar.
  // Lista de conversas do WhatsApp: nome e contador de não lidas de cada
  // linha visível ("3 mensagens não lidas"). Conversa sem contador foi lida,
  // inclusive no celular. Fica só na memória do Papeo.
  const UNREAD_LABEL = /n[aã]o lid|unread|no le[ií]d/i;
  const chatList = () => {
    const pane = document.querySelector("#pane-side");
    if (!pane) return null;
    const out = [];
    for (const row of pane.querySelectorAll('[role="row"]')) {
      const title = (row.querySelector("span[title]")?.getAttribute("title") || "").replace(/\s+/g, " ").trim().slice(0, 200);
      if (!title) continue;
      let unread = 0;
      for (const el of row.querySelectorAll("[aria-label]")) {
        const label = el.getAttribute("aria-label") || "";
        if (UNREAD_LABEL.test(label)) {
          unread = Number((label.match(/\d[\d.]*/)?.[0] || "1").replace(/\./g, "")) || 1;
          break;
        }
      }
      out.push([title, unread]);
      if (out.length >= 60) break;
    }
    return out;
  };
  // Só informa presença de rascunho. A troca de conta tira o foco do
  // editor antes de esconder a página. Lembra os campos que receberam
  // edição, sem copiar o texto nem reter a árvore após a remoção.
  const editors = new Set();
  const hasText = (el) => {
    if (!el || el.isConnected === false) return false;
    const value = el.isContentEditable ? el.textContent : el.tagName === "TEXTAREA" ? el.value : "";
    return (value || "").replace(/[\u200B-\u200D\u2060\uFEFF]/g, "").trim().length > 0;
  };
  document.addEventListener("input", (event) => {
    const field = event.target;
    if (field?.isContentEditable || field?.tagName === "TEXTAREA") editors.add(field);
  }, true);
  const drafting = () => {
    try {
      for (const field of editors) {
        if (!hasText(field)) editors.delete(field);
      }
      return editors.size > 0 || hasText(document.activeElement);
    } catch (_) {
      return false;
    }
  };
  let lastList = "";
  // Lê a página uma vez só por tique: lista, não lidas e conversa aberta.
  const pageState = () => {
    const chat = currentChat();
    const list = chatList();
    const unread = pageUnread();
    // Diagnóstico nunca derruba o sinal de vida.
    let found;
    try {
      found = probes();
    } catch (_) {
      found = undefined;
    }
    const key = JSON.stringify([list, unread, MAIL_SUBJECT[site()] ? chat : null, found]);
    return { chat, list, unread, probes: found, key };
  };
  let lastReport = 0;
  let ticks = 0;
  const report = (page) => {
    lastReport = Date.now();
    ticks = 0;
    lastChat = page.chat;
    lastList = page.key;
    invoke("service_status", {
      loggedOut: loggedOut(),
      media: mediaActive(),
      draft: drafting(),
      chat: lastChat ?? null,
      list: page.list,
      unread: page.unread ?? null,
      probes: page.probes ?? null,
    });
  };
  // Sempre completo: também desfaz não lidas que a página já mostra lidas.
  const heartbeat = () => report(pageState());
  // Clique na página: na tela dividida do Papeo, esta metade fica em foco.
  window.addEventListener("focus", () => invoke("service_status", { loggedOut: loggedOut(), focus: true }));
  // Um único relógio evita varrer o DOM duas vezes a cada 20 s.
  // Se timers ocultos forem atrasados, o primeiro tique vencido já avisa.
  // A lista mudou (conversa lida, mensagem nova, e-mail aberto): avisa logo.
  // Vale também oculta: é o que mantém o contador da bandeja em dia.
  setInterval(() => {
    const page = pageState();
    if (++ticks >= 4 || Date.now() - lastReport >= 20000 || page.key !== lastList) report(page);
  }, 5000);
  // Trocou de conversa (clique ou teclado): avisa logo. Cliques seguidos
  // viram uma verificação só.
  let chatTimer = 0;
  const chatChanged = () => {
    clearTimeout(chatTimer);
    chatTimer = setTimeout(() => {
      const chat = currentChat();
      if (chat !== undefined && chat !== lastChat) heartbeat();
    }, 400);
  };
  document.addEventListener("click", chatChanged, true);
  document.addEventListener("keyup", (e) => e.key === "Enter" || e.key === "Escape" ? chatChanged() : undefined, true);
  // O Gmail navega pelo endereço (#inbox/…) e demora um pouco a desenhar.
  window.addEventListener("hashchange", () => {
    chatChanged();
    setTimeout(chatChanged, 1500);
  });
  // Uma mídia começou: avisa logo (no máximo a cada 5 s).
  let lastPlayBeat = 0;
  document.addEventListener(
    "play",
    () => {
      const now = Date.now();
      if (now - lastPlayBeat < 5000) return;
      lastPlayBeat = now;
      heartbeat();
    },
    true,
  );
  window.addEventListener("load", () => setTimeout(heartbeat, 4000));
  // Último estado de mídia e rascunhos antes de o motor reduzir os timers.
  document.addEventListener("visibilitychange", heartbeat);

  // Abrir conversa a pedido do Papeo (barra de menus, busca ⌘K): preenche a
  // busca do próprio site e abre a conversa quando não há dúvida: nome exato
  // (mensagens recentes) ou um único resultado (nome digitado na busca).
  // Só age nos mensageiros conhecidos; nada é enviado de volta ao app.
  const SEARCH_BOX = {
    "web.whatsapp.com": [
      '#side [contenteditable="true"][role="textbox"]',
      '#side input[type="text"]',
      '#side [contenteditable="true"]',
      'input[role="textbox"][aria-label]',
    ],
    "web.telegram.org": ["#telegram-search-input", ".SearchInput input", "input.input-search-input"],
    // Spec 43 — CANDIDATOS NÃO MEDIDOS (sem conta real ainda): só valem com
    // `SITE_REPLY_READY` ligado, depois de conferidos.
    slack: ['[data-qa="top_nav_search"]', 'input[data-qa="search_input"]'],
    teams: ['#ms-searchux-input', 'input[data-tid="searchInputField"]'],
  };
  const CHAT_TITLES = {
    "web.whatsapp.com": "#pane-side span[title]",
    "web.telegram.org": ".chat-list .ListItem .fullName, .search-section .ListItem .fullName, .chatlist .peer-title",
    slack: '[data-qa="channel_sidebar_name_button"] .p-channel_sidebar__name, [data-qa="channel_sidebar"] .p-channel_sidebar__name',
    teams: '[data-tid="chat-list-item-title"], [data-tid="simple-collab-dnd-rail"] [data-tid*="title"]',
  };
  const findSearchBox = () => {
    for (const sel of SEARCH_BOX[messengerHost()] || []) {
      const el = document.querySelector(sel);
      if (el) return el;
    }
    return null;
  };
  const typeInto = (el, text) => {
    el.focus();
    if (el.isContentEditable) {
      document.execCommand("selectAll", false);
      document.execCommand("insertText", false, text);
    } else {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
      setter.call(el, text);
      el.dispatchEvent(new Event("input", { bubbles: true }));
    }
  };
  // O clique vai no próprio nome: o evento sobe até o elemento da lista que
  // o site escuta (disparado na linha, não desceria até ele).
  const press = (el) => {
    for (const type of ["mousedown", "mouseup", "click"]) {
      el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, view: window }));
    }
  };
  const fold = (s) => s.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
  const chatTitles = () => {
    const sel = CHAT_TITLES[messengerHost()];
    if (!sel) return [];
    return [...document.querySelectorAll(sel)].map((el) => ({
      el,
      title: (el.getAttribute("title") || el.textContent || "").trim(),
    }));
  };
  // Exato: o nome inteiro. Senão: só se uma única conversa contém o texto.
  const openMatch = (name, exact) => {
    const all = chatTitles();
    let hit;
    if (exact) {
      hit = all.find((c) => c.title === name);
    } else {
      const q = fold(name);
      const found = all.filter((c) => fold(c.title).includes(q));
      if (new Set(found.map((c) => c.title)).size === 1) hit = found[0];
    }
    if (!hit) return false;
    press(hit.el);
    return true;
  };
  const outlookSearchBox = () =>
    document.querySelector('#topSearchInput, input[aria-label="Search" i], input[aria-label="Pesquisar" i]');
  // E-mail: busca o texto (assunto ou remetente) na caixa do próprio site e
  // abre o e-mail se a busca trouxer um só, que contenha o texto.
  const MAIL_SEARCH = {
    gmail: {
      ready: () => Boolean(document.querySelector('a[href$="#inbox"]')),
      search: (q) => {
        const phrase = `"${q.replace(/"/g, " ").trim()}"`;
        location.hash = "#search/" + encodeURIComponent(phrase).replace(/%20/g, "+");
      },
      rows: () => [...document.querySelectorAll('div[role="main"] tr.zA')].filter(visible),
    },
    roundcube: {
      ready: () => Boolean(window.rcmail?.gui_objects?.qsearchbox),
      search: (q) => {
        const rc = window.rcmail;
        const box = rc.gui_objects.qsearchbox;
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
        setter.call(box, q);
        rc.command("search", q);
      },
      rows: () => [...document.querySelectorAll("#messagelist tbody tr")].filter(visible),
    },
    // Outlook (pessoal e Microsoft 365): caixa de busca do topo; a busca
    // roda com Enter e os resultados aparecem como opções da lista.
    outlook: {
      ready: () => Boolean(outlookSearchBox()),
      search: (q) => {
        const box = outlookSearchBox();
        box.focus?.();
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
        setter.call(box, q);
        box.dispatchEvent(new Event("input", { bubbles: true }));
        for (const type of ["keydown", "keyup"]) {
          box.dispatchEvent(new KeyboardEvent(type, { key: "Enter", code: "Enter", keyCode: 13, bubbles: true }));
        }
      },
      // Só a lista de e-mails (não as sugestões da busca).
      rows: () => [...document.querySelectorAll('[role="main"] [role="listbox"] [role="option"]')].filter(visible),
    },
  };
  const openMail = (provider, name) => {
    let tries = 0;
    const step = () => {
      if (!provider.ready()) {
        if (++tries < 40) setTimeout(step, 500);
        return;
      }
      provider.search(name);
      const q = fold(name);
      let picks = 0;
      const pick = () => {
        const rows = provider.rows();
        if (rows.length === 1 && fold(rows[0].textContent || "").includes(q)) {
          press(rows[0]);
          return;
        }
        if (++picks < 16) setTimeout(pick, 500);
      };
      setTimeout(pick, 1200);
    };
    step();
  };
  const openChat = (query, exact) => {
    const name = String(query || "").trim();
    const mail = MAIL_SEARCH[site()];
    // Assunto longo chega encurtado ("…"): busca só o começo.
    if (name && mail) return openMail(mail, name.replace(/\s*…$/, ""));
    if (!name || !SEARCH_BOX[messengerHost()]) return;
    let tries = 0;
    const step = () => {
      if (exact && openMatch(name, true)) return;
      const box = findSearchBox();
      // O site ainda carregando: tenta por até ~20 s.
      if (!box) {
        if (++tries < 40) setTimeout(step, 500);
        return;
      }
      typeInto(box, name);
      // Espera a lista filtrar antes de decidir; desiste em ~4 s.
      let picks = 0;
      const pick = () => {
        if (!openMatch(name, Boolean(exact)) && ++picks < 12) setTimeout(pick, 300);
      };
      setTimeout(pick, 700);
    };
    step();
  };
  Object.defineProperty(window, "__papeoOpenChat", { value: openChat });

  // Resposta rápida (mini janela, notificação): abre a conversa exata,
  // confere o nome no cabeçalho, escreve no campo do próprio site e envia.
  // Nunca envia para outra conversa nem por cima de um rascunho. O Papeo
  // acompanha pelo `__papeoReplyStatus`; nada além disso volta ao app.
  // Slack e Teams: CANDIDATOS NÃO MEDIDOS (spec 43, tarefa 1). O campo é
  // o da conversa principal; o do painel de fio (thread) tem seletor
  // próprio em `THREAD_PANE` e é recusado.
  const CHAT_HEADER = {
    "web.whatsapp.com": '#main header span[title], #main header span[dir="auto"]',
    "web.telegram.org": ".MiddleHeader .fullName, .chat-info .peer-title, .ChatInfo .fullName",
    slack: '[data-qa="channel_name"], .p-view_header__channel_title',
    teams: '[data-tid="chat-header-title"], [data-tid="chat-title"]',
  };
  const COMPOSER = {
    "web.whatsapp.com": ['#main footer [contenteditable="true"][role="textbox"]', '#main footer [contenteditable="true"]'],
    "web.telegram.org": ["#editable-message-text", '.input-message-input[contenteditable="true"]'],
    slack: ['.p-workspace__primary_view [data-qa="message_input"] [contenteditable="true"]'],
    teams: ['[data-tid="ckeditor"][contenteditable="true"]:not([data-tid*="reply"])'],
  };
  const SEND_BUTTON = {
    "web.whatsapp.com": [
      '#main footer button[aria-label="Send"]',
      '#main footer button[aria-label="Enviar"]',
      '#main footer [data-icon*="send"]',
    ],
    "web.telegram.org": [".Composer button.send", "button.btn-send", ".btn-send"],
    slack: ['.p-workspace__primary_view [data-qa="texty_send_button"]'],
    teams: ['[data-tid="newMessageCommands-send"]'],
  };
  // Painel de fio (thread) aberto ao lado: um campo dentro dele nunca é o
  // da conversa (R12).
  const THREAD_PANE = {
    slack: '.p-flexpane, [data-qa="threads_flexpane"]',
    teams: '[data-tid="right-rail"], [data-tid="thread-pane"]',
  };
  // Diagnóstico dos sites (spec 14): o Papeo pergunta se os pontos de apoio
  // usados acima existem na página. Só presença (true/false); null = não dá
  // para avaliar agora (ex.: campo de texto sem conversa aberta). Nenhum
  // texto da página vai junto.
  const shimStart = Date.now();
  const PROBE_WARMUP = 30000;
  const CHAT_OPEN = {
    "web.whatsapp.com": () => Boolean(document.querySelector("#main")),
    "web.telegram.org": () => (location.hash || "").length > 1,
    slack: () => Boolean(document.querySelector(CHAT_HEADER.slack)),
    teams: () => Boolean(document.querySelector(CHAT_HEADER.teams)),
  };
  const has = (sel) => Boolean(document.querySelector(sel));
  // Cada ponto só é julgado quando a tela em que ele vive está aberta: a
  // busca, com a lista de conversas à vista (a aba Status do WhatsApp e as
  // Configurações do Telegram trocam o painel); o campo de texto, com o nome
  // da conversa no cabeçalho (canais e grupos só de avisos não têm campo:
  // o Papeo só desconfia quando falta em mais de uma conversa).
  const messengerProbes = (host) => {
    const list = has(CHAT_TITLES[host]);
    const header = CHAT_OPEN[host]() ? has(CHAT_HEADER[host]) : null;
    return {
      list,
      search: list ? Boolean(findSearchBox()) : null,
      header,
      composer: header ? Boolean(first(COMPOSER[host])) : null,
    };
  };
  // Gmail: e-mail aberto = último trecho do endereço é o id da mensagem
  // ("#inbox/<id>", "#label/X/<id>", "#search/q/<id>"; "#search/<q>" e
  // "#label/<nome>" não).
  const gmailMessageOpen = () => {
    const parts = (location.hash || "").split("/");
    const min = parts[0] === "#search" || parts[0] === "#label" ? 3 : 2;
    return parts.length >= min && /^[A-Za-z0-9]{16,}$/.test(parts.at(-1));
  };
  const PROBES = {
    "web.whatsapp.com": () => messengerProbes("web.whatsapp.com"),
    "web.telegram.org": () => messengerProbes("web.telegram.org"),
    gmail: () => ({
      inbox: has('a[href$="#inbox"]'),
      subject: gmailMessageOpen() ? Boolean(MAIL_SUBJECT.gmail()) : null,
    }),
    // Outlook: a Caixa de Entrada só com a lista de pastas à vista (o
    // painel pode estar recolhido); o assunto, fora de um rascunho aberto.
    outlook: () => ({
      inbox: has('[role="tree"]') ? MAIL_UNREAD.outlook() !== undefined : null,
      search: Boolean(outlookSearchBox()),
      subject:
        /\/id\//.test(location.pathname || "") && !has('[contenteditable="true"][role="textbox"]')
          ? Boolean(MAIL_SUBJECT.outlook())
          : null,
    }),
    // Roundcube: só na lista de e-mails (escrevendo ou lendo em tela cheia,
    // a busca e o contador não estão na página).
    roundcube: () => {
      const rc = window.rcmail;
      const mail = rc?.env?.task === "mail" && !rc.env.action;
      return {
        inbox: mail ? typeof rc.env.unread_counts?.INBOX === "number" || has("#mailboxlist li.inbox") : null,
        search: mail ? Boolean(rc.gui_objects?.qsearchbox) : null,
      };
    },
  };
  const probes = () => {
    if (Date.now() - shimStart < PROBE_WARMUP || document.readyState !== "complete") return undefined;
    const messenger = messengerHost();
    const check = PROBES[site()] || (messenger ? () => messengerProbes(messenger) : null);
    if (!check || loggedOut()) return undefined;
    try {
      return check();
    } catch (_) {
      return undefined;
    }
  };

  const first = (sels) => {
    for (const sel of sels || []) {
      const el = document.querySelector(sel);
      if (el) return el;
    }
    return null;
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const waitFor = async (fn, ms) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = fn();
      if (v || Date.now() > end) return v;
      await sleep(250);
    }
  };
  const headerIs = (name) => {
    const sel = CHAT_HEADER[messengerHost()];
    if (!sel) return false;
    return [...document.querySelectorAll(sel)].some(
      (el) => (el.getAttribute("title") || el.textContent || "").trim() === name,
    );
  };
  const textOf = (el) => (el.isContentEditable ? el.innerText : el.value || "").trim();
  const insertLines = (el, text) => {
    el.focus();
    text.split("\n").forEach((line, i) => {
      if (i) document.execCommand("insertLineBreak", false);
      if (line) document.execCommand("insertText", false, line);
    });
  };
  const replyStatus = new Map();
  const cancelled = new Set();
  let replyQueue = Promise.resolve();
  const norm = (s) => String(s || "").replace(/\s+/g, " ").trim();
  // Desfaz só o texto que o Papeo escreveu (nunca um rascunho seu).
  const clearOurs = (box, text) => {
    if (norm(textOf(box)) !== norm(text)) return;
    box.focus();
    document.execCommand("selectAll", false);
    document.execCommand("delete", false);
  };
  // Mais de uma conversa com o mesmo nome na lista: não dá para ter certeza.
  // Só antes de buscar: nos resultados da busca, mensagens também trazem o
  // nome da conversa e dariam falso "repetido".
  const ambiguous = (name) => chatTitles().filter((c) => c.title === name).length > 1;
  // Cada pedido tem prazo (contado desde que entrou na fila) e pode ser
  // cancelado pelo Papeo: depois disso nada é escrito nem enviado, e um
  // novo pedido não duplica a mensagem.
  const deliver = async (job) => {
    const { key, name, text, deadline } = job;
    const host = messengerHost();
    const stop = () => cancelled.has(key) || Date.now() > deadline;
    const left = () => Math.max(0, deadline - Date.now());
    if (!host || !COMPOSER[host]) return "unsupported";
    if (stop()) return "timeout";
    if (ambiguous(name)) return "ambiguous";
    if (!headerIs(name)) {
      openChat(name, true);
      if (!(await waitFor(() => headerIs(name), Math.min(15000, left())))) {
        return stop() ? "timeout" : "chat";
      }
    }
    const box = await waitFor(() => first(COMPOSER[host]), Math.min(5000, left()));
    if (!box) return stop() ? "timeout" : "composer";
    // Campo de um fio (thread), ou o fio com o foco: não é a conversa (R12).
    const thread = THREAD_PANE[host];
    if (thread && (box.closest?.(thread) || document.activeElement?.closest?.(thread))) return "thread";
    if (textOf(box)) return "draft";
    if (stop()) return "timeout";
    insertLines(box, text);
    if (!(await waitFor(() => textOf(box), 2000))) return "type";
    // O botão pode trocar de lugar enquanto o texto entra.
    await sleep(150);
    if (!headerIs(name)) {
      clearOurs(box, text);
      return "chat";
    }
    if (stop()) {
      clearOurs(box, text);
      return "timeout";
    }
    const button = first(SEND_BUTTON[host]);
    if (button) {
      press(button.closest("button") || button);
    } else {
      const k = { key: "Enter", code: "Enter", keyCode: 13, which: 13, bubbles: true, cancelable: true };
      box.dispatchEvent(new KeyboardEvent("keydown", k));
      box.dispatchEvent(new KeyboardEvent("keyup", k));
    }
    const current = () => first(COMPOSER[host]) || box;
    if (await waitFor(() => !textOf(current()), 8000)) return "ok";
    // O texto continua no campo: não foi enviado. Limpa para não virar
    // "rascunho" e travar a próxima resposta.
    if (norm(textOf(current())) === norm(text)) {
      clearOurs(current(), text);
      return "send";
    }
    return "unsure";
  };
  const reply = (id, chat, text, timeoutMs) => {
    const key = String(id);
    const name = String(chat || "").trim();
    const body = String(text || "").trim();
    if (!name || !body) {
      replyStatus.set(key, "empty");
      return;
    }
    const ms = Math.min(Math.max(Number(timeoutMs) || 30000, 1000), 60000);
    const job = { key, name, text: body, deadline: Date.now() + ms };
    replyStatus.set(key, "pending");
    replyQueue = replyQueue
      .then(() => deliver(job))
      .catch(() => "error")
      .then((result) => {
        replyStatus.set(key, result);
        cancelled.delete(key);
        // Não acumula: o Papeo lê o resultado em segundos.
        setTimeout(() => replyStatus.delete(key), 120000);
      });
  };
  Object.defineProperty(window, "__papeoReply", { value: reply });
  Object.defineProperty(window, "__papeoReplyStatus", {
    value: (id) => replyStatus.get(String(id)) || "unknown",
  });
  Object.defineProperty(window, "__papeoReplyCancel", {
    value: (id) => {
      if (replyStatus.get(String(id)) === "pending") cancelled.add(String(id));
    },
  });

  const send = (title, options) => {
    const o = options || {};
    invoke("service_notify", {
      title: title == null ? "" : String(title),
      body: o.body == null ? "" : String(o.body),
      silent: Boolean(o.silent),
    });
  };

  class PapeoNotification extends EventTarget {
    constructor(title, options) {
      super();
      options = options ?? {};
      this.title = String(title ?? "");
      this.body = options.body ?? "";
      this.tag = options.tag ?? "";
      this.icon = options.icon ?? "";
      this.data = options.data ?? null;
      this.silent = Boolean(options.silent);
      this.onclick = null;
      this.onclose = null;
      this.onerror = null;
      this.onshow = null;
      send(this.title, options);
      queueMicrotask(() => this.#fire("show"));
    }

    #fire(type) {
      const event = new Event(type);
      this.dispatchEvent(event);
      this[`on${type}`]?.call(this, event);
    }

    close() {
      this.#fire("close");
    }

    static get permission() {
      return "granted";
    }

    static requestPermission(callback) {
      callback?.("granted");
      return Promise.resolve("granted");
    }

    static get maxActions() {
      return 0;
    }
  }

  Object.defineProperty(window, "Notification", {
    value: PapeoNotification,
    writable: true,
    configurable: true,
  });

  const permissions = navigator.permissions;
  if (permissions?.query) {
    const query = permissions.query.bind(permissions);
    permissions.query = (descriptor) =>
      descriptor?.name === "notifications"
        ? Promise.resolve(
            Object.assign(new EventTarget(), { name: "notifications", state: "granted", onchange: null }),
          )
        : query(descriptor);
  }

  if (window.ServiceWorkerRegistration?.prototype) {
    window.ServiceWorkerRegistration.prototype.showNotification = function (title, options) {
      send(title, options);
      return Promise.resolve();
    };
    window.ServiceWorkerRegistration.prototype.getNotifications = () => Promise.resolve([]);
  }
})();
