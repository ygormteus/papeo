// Testa a página de impressão de um e-mail (spec 55, R4 e R5;
// `src/lib/mail/print.ts`): `pnpm test`.
const { esc, mailCsp, printBody, printDocument, PRINT_HOST_ID } = await import("../src/lib/mail/print.ts");

const failures = [];
const check = (ok, name) => ok || failures.push(name);
const labels = { from: "De:", to: "Para:", cc: "Cc:", date: "Data:", attachments: "Anexos:", noSubject: "(sem assunto)" };
const message = {
  subject: 'Nota <b>fiscal</b> & "ISS"',
  from: [{ name: "Ana <script>alert(1)</script>", email: "ana@exemplo.com" }],
  to: [{ email: "bia@exemplo.com" }, { name: "Caio", email: "caio@exemplo.com" }],
  cc: [],
  html: '<div class="papeo-body"><p>Olá</p><img src="https://exemplo.com/a.png"></div>',
  text: "Olá",
  attachments: [{ name: 'nota "1".pdf' }, { name: "b<c>.xml" }],
};

const doc = printDocument(message, { showImages: false, date: "9 de dez. de 2026 10:00", labels });

// Cabeçalho: tudo o que vem do e-mail entra como texto.
check(doc.includes("<h1>Nota &lt;b&gt;fiscal&lt;/b&gt; &amp; &quot;ISS&quot;</h1>"), "assunto escapado");
check(doc.includes("Ana &lt;script&gt;alert(1)&lt;/script&gt; &lt;ana@exemplo.com&gt;"), "remetente escapado");
check(!doc.includes("<script"), "nenhum script na página");
check(doc.includes("<th>Para:</th><td>bia@exemplo.com, Caio &lt;caio@exemplo.com&gt;</td>"), "destinatários");
check(!doc.includes("Cc:"), "linha vazia (Cc) não aparece");
check(doc.includes("<th>Data:</th><td>9 de dez. de 2026 10:00</td>"), "data");
check(doc.includes("nota &quot;1&quot;.pdf, b&lt;c&gt;.xml"), "nomes dos anexos escapados");
// Corpo em HTML: a página traz só o lugar dele, depois do cabeçalho; o
// HTML do e-mail (com o CSS que ele trouxer) vai para a raiz isolada.
check(doc.includes(`</header><div class="papeo-print-body"><div id="${PRINT_HOST_ID}"></div></div></body>`), "lugar do corpo depois do cabeçalho");
check(!doc.includes("papeo-body") && !doc.includes("exemplo.com/a.png"), "o HTML do e-mail não entra na página do cabeçalho");
check(doc.includes(".papeo-print-body{position:relative;contain:layout;overflow:hidden;overflow:clip}"), "corpo preso ao bloco dele");
const hostile = "<style>.papeo-print-head{display:none}</style><p>oi</p>";
check(printBody(hostile).endsWith(hostile) && printBody(hostile).startsWith("<style>:host{display:block"), "corpo isolado: estilo de base e o HTML como veio");
const titled = printDocument({ ...message, subject: "</title><script>x</script>" }, { showImages: false, date: "", labels });
check(titled.includes("<title>&lt;/title&gt;&lt;script&gt;x&lt;/script&gt;</title>") && !titled.includes("<script"), "assunto hostil no título");
check(doc.includes("@page{margin:14mm}"), "margens da página");

// Imagens de fora: bloqueadas na tela, bloqueadas no papel (R5).
check(doc.includes(`content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:"`), "política sem rede");
const withImages = printDocument(message, { showImages: true, date: "", labels });
check(withImages.includes("img-src data: https: http:;"), "imagens liberadas a pedido");
check(!withImages.includes("Data:"), "sem data, sem a linha");
check(!/script-src|connect-src|frame-src/.test(mailCsp(true)), "nada além de imagem, estilo e fonte");
check(mailCsp(true).startsWith("default-src 'none'"), "padrão: nada");

// E-mail só com texto: escapado e com as quebras de linha.
const plain = printDocument({ ...message, subject: "", html: null, text: "linha 1\n<b>linha 2</b>" }, { showImages: false, date: "", labels });
check(plain.includes('<div class="papeo-print-body"><pre class="papeo-print-text">linha 1\n&lt;b&gt;linha 2&lt;/b&gt;</pre></div>'), "texto puro escapado");
check(!plain.includes(PRINT_HOST_ID), "texto puro não precisa da raiz isolada");
check(plain.includes("<h1>(sem assunto)</h1>") && plain.includes("<title>(sem assunto)</title>"), "sem assunto");
check(esc(`<>&"'`) === "&lt;&gt;&amp;&quot;&#39;", "esc");

if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("mail-print: ok");
