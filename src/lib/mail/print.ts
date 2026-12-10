// Documento do corpo de um e-mail (quadro do leitor) e a página de
// impressão (spec 55, R4 e R5). Puro: os textos da interface, a data e os
// tamanhos chegam prontos. Testado em `tests/mail-print.test.mjs`.

export interface PrintAddr {
  name?: string | null;
  email: string;
}

export interface PrintMessage {
  subject: string;
  from: PrintAddr[];
  to: PrintAddr[];
  cc: PrintAddr[];
  /** HTML já limpo pelo backend (`sanitize_html`). */
  html?: string | null;
  text: string;
  attachments: { name: string }[];
}

export interface PrintLabels {
  from: string;
  to: string;
  cc: string;
  date: string;
  attachments: string;
  noSubject: string;
}

/** Política do quadro que mostra um e-mail: nada de scripts nem de rede;
 * imagens e fontes de fora só com `showImages`. */
export function mailCsp(showImages: boolean): string {
  const img = showImages ? "data: https: http:" : "data:";
  const remote = showImages ? " https:" : "";
  return `default-src 'none'; img-src ${img}; style-src 'unsafe-inline'${remote}; font-src data:${remote}`;
}

const ESCAPES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" };

/** Texto que entra no HTML como texto (nomes, endereços e assunto vêm de
 * quem mandou o e-mail). */
export function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => ESCAPES[c]);
}

function people(list: PrintAddr[]): string {
  return list.map((a) => (a.name && a.email ? `${a.name} <${a.email}>` : a.name || a.email)).join(", ");
}

const FONT = '14px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif';

// `.papeo-print-body` prende o corpo do e-mail: é o bloco de referência de
// tudo o que o e-mail posicionar (`contain: layout`, também para `fixed`) e
// corta o que tentar sair dele, para nada cobrir o cabeçalho.
const PRINT_STYLE =
  "@page{margin:14mm}" +
  `html,body{margin:0;background:#fff;color:#1f2328;font:${FONT};overflow-wrap:break-word}` +
  ".papeo-print-head{padding:0 0 10px;margin:0 0 14px;border-bottom:1px solid #999}" +
  ".papeo-print-head h1{margin:0 0 8px;font-size:18px;line-height:1.3}" +
  ".papeo-print-head table{border-collapse:collapse;font-size:12.5px}" +
  ".papeo-print-head th{padding:1px 10px 1px 0;text-align:left;vertical-align:top;font-weight:600;white-space:nowrap;color:#444}" +
  ".papeo-print-head td{padding:1px 0}" +
  ".papeo-print-body{position:relative;contain:layout;overflow:hidden;overflow:clip}" +
  // Navegador sem `contain` (WebKit antigo): outro jeito de prender `fixed`.
  "@supports not (contain:layout){.papeo-print-body{transform:translate(0)}}" +
  ".papeo-print-text{margin:0;white-space:pre-wrap;font:inherit}";

/** Estilo de base do corpo, dentro da raiz isolada (o mesmo do quadro do
 * leitor, sem as alturas de tela). */
const BODY_STYLE =
  `:host{display:block;color:#1f2328;font:${FONT};overflow-wrap:break-word}` +
  "img{max-width:100%;height:auto}table{max-width:100%}pre{white-space:pre-wrap}";

/** Onde o corpo em HTML entra (`printBody`), depois de o quadro carregar. */
export const PRINT_HOST_ID = "papeo-print-host";

/** O que vai na raiz isolada (shadow root) do corpo: o estilo de base e o
 * HTML do e-mail. O CSS do e-mail (o `sanitize_html` deixa `<style>`,
 * `class` e `style` passarem) só alcança o que está dentro dela: não
 * esconde nem reescreve o cabeçalho, que diz quem mandou e quando. */
export function printBody(html: string): string {
  return `<style>${BODY_STYLE}</style>${html}`;
}

/** Página de impressão de `m`: cabeçalho (assunto, De, Para, Cc, data e
 * nomes dos anexos, tudo escapado) e o corpo. `date` já vem formatada. O
 * corpo em HTML não vem aqui: a página traz só o lugar dele
 * (`PRINT_HOST_ID`), e quem monta o quadro o põe numa raiz isolada com
 * `printBody`. O corpo só de texto já vem, escapado. */
export function printDocument(m: PrintMessage, o: { showImages: boolean; date: string; labels: PrintLabels }): string {
  const rows: [string, string][] = [
    [o.labels.from, people(m.from)],
    [o.labels.to, people(m.to)],
    [o.labels.cc, people(m.cc)],
    [o.labels.date, o.date],
    [o.labels.attachments, m.attachments.map((a) => a.name).join(", ")],
  ];
  const head = rows
    .filter(([, value]) => value)
    .map(([label, value]) => `<tr><th>${esc(label)}</th><td>${esc(value)}</td></tr>`)
    .join("");
  const body = m.html ? `<div id="${PRINT_HOST_ID}"></div>` : `<pre class="papeo-print-text">${esc(m.text)}</pre>`;
  return (
    `<!doctype html><html><head><meta charset="utf-8">` +
    `<meta http-equiv="Content-Security-Policy" content="${mailCsp(o.showImages)}">` +
    `<base target="_blank"><title>${esc(m.subject || o.labels.noSubject)}</title><style>${PRINT_STYLE}</style></head>` +
    `<body><header class="papeo-print-head"><h1>${esc(m.subject || o.labels.noSubject)}</h1><table>${head}</table></header>` +
    `<div class="papeo-print-body">${body}</div></body></html>`
  );
}
