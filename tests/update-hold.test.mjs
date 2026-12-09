// Testa o "há algo por enviar" que segura a atualização sozinha (spec 10,
// R11; `src/lib/updateHold.ts`): `pnpm test`.
const { createUpdateHold } = await import("../src/lib/updateHold.ts");

const failures = [];
const settle = () => new Promise((r) => setTimeout(r, 0));

// Só avisa quando o conjunto passa de vazio a ocupado, ou volta.
{
  const sent = [];
  const hold = createUpdateHold((v) => sent.push(v));
  hold("wa:1", false); // nada ainda: nenhum aviso
  await settle();
  hold("wa:1", true); // primeiro motivo: avisa
  await settle();
  hold("wa:1", true); // repetido: não avisa de novo
  hold("mail:2", true); // segundo motivo: continua segurando, sem novo aviso
  await settle();
  hold("wa:1", false); // ainda resta o e-mail
  await settle();
  hold("mail:2", false); // esvaziou: solta
  await settle();
  hold("mail:2", false);
  hold("talk:3", true);
  await settle();
  const got = sent.join(",");
  if (got !== "true,false,true") failures.push(`avisos: ${got}`);
}

// Soltar e segurar de novo no mesmo instante (um efeito que roda outra vez)
// não manda nada: o backend nunca vê "solto" com texto escrito.
{
  const sent = [];
  const hold = createUpdateHold((v) => sent.push(v));
  hold("wa:1", true);
  await settle();
  hold("wa:1", false);
  hold("wa:1", true);
  await settle();
  hold("wa:1", false);
  hold("wa:2", true); // troca de conta com rascunho nas duas
  await settle();
  if (sent.join(",") !== "true") failures.push(`mesmo instante: ${sent.join(",")}`);
}

// Os avisos saem um de cada vez, na ordem, mesmo com envio lento ou com
// falha; a página recarregada começa soltando o que a anterior segurava.
{
  const started = [];
  let running = 0;
  let overlap = false;
  const send = async (v) => {
    running += 1;
    if (running > 1) overlap = true;
    started.push(v);
    await new Promise((r) => setTimeout(r, v ? 15 : 1));
    running -= 1;
    if (started.length === 2) throw new Error("falhou");
  };
  const hold = createUpdateHold(send, { reset: true });
  hold("wa:1", true);
  await settle();
  hold("wa:1", false);
  await settle();
  hold("wa:1", true);
  await new Promise((r) => setTimeout(r, 80));
  if (started.join(",") !== "false,true,false,true") failures.push(`ordem: ${started.join(",")}`);
  if (overlap) failures.push("dois avisos ao mesmo tempo");
}

// Aviso que falhou: o backend pode não saber, então a próxima chamada
// manda de novo mesmo sem o conjunto mudar.
{
  const sent = [];
  let fail = true;
  const hold = createUpdateHold(async (v) => {
    sent.push(v);
    if (fail) throw new Error("falhou");
  });
  hold("wa:1", true);
  await settle();
  await settle();
  fail = false;
  hold("wa:1", true);
  await settle();
  await settle();
  if (sent.join(",") !== "true,true") failures.push(`reenvio: ${sent.join(",")}`);
}

if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("update-hold: ok");
