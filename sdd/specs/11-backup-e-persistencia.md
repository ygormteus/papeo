# 11 — Backup e persistência

- **Estado:** entregue (0.1–0.13), retroativa
- **Relacionadas:** 01, 07

## Requisitos

- **R1.** O Papeo deve exportar e importar um backup (`kind:
  "papeo-backup"`) com contas, configurações e tarefas, sem logins, PIN,
  senhas de e-mail nem preferências de atualização.
- **R2.** Se o backup tiver qualquer item inválido, então o Papeo deve
  recusá-lo inteiro e mostrar uma prévia antes de restaurar.
- **R3.** Ao restaurar, o Papeo deve manter os logins das sessões que já
  existem neste computador e não apagar pastas de sessão de contas fora do
  backup.
- **R4.** Ao carregar `services.json`, o Papeo deve descartar só a conta
  inválida (guardando o original como `.json.corrompido`) e encurtar nomes
  longos.
- **R5.** Se o arquivo for ilegível, então o Papeo deve preservá-lo como
  `.corrompido` e abrir com os padrões. Se for de uma versão mais nova,
  então o Papeo deve mostrar o que entende dele e não gravar por cima (a
  sessão grava em `services.sessao.json`, como em R6). O mesmo vale para
  um serviço ou configuração que não desserializa (tipo novo de serviço,
  valor fora da faixa, que uma versão mais nova pode gravar sem mudar
  `version`): sai só da memória, sem levar o resto (revisão 2026-12).
- **R6.** Se `services.json` não puder ser gravado, então o Papeo deve gravar
  a sessão em `services.sessao.json` e não limpar sessões órfãs.
- **R7.** O Papeo deve gravar de forma atômica (arquivo temporário próprio
  de cada gravação, `fsync`, troca de nome; o temporário sai se a gravação
  falhar).
- **R8.** Todo campo novo deve ler arquivos antigos (`serde(default)`) com
  teste.
- **R9.** O Papeo deve listar as sessões órfãs e deixar a pessoa apagá-las.
- **R10.** O cofre de senhas (macOS/Linux) e `sync.json` ilegíveis não podem ser substituídos por dados vazios: conteúdo inválido vai para `.corrompido` antes de gravar; arquivo que existe e não abre não é gravado por cima nesta sessão.
- **R11.** A restauração deve recusar o backup com qualquer tarefa ou anotação inválida (`Organizer::validated`) e trocar tarefas e contas no mesmo lock, gravando fora dele; se as tarefas ou as contas (`services.json`) não gravarem, tudo volta, na memória e no disco.
- **R12.** A restauração deve manter a pasta de downloads deste computador
  (ela só muda pelo seletor, que confere a pasta); o backup não a troca
  (revisão 2026-12).

## Design

`papeo_core::store` (`load_guarded`, `write_atomic`, sanitização estrita do
backup), `state.rs` (`DiskWriter`), comandos `export_config`,
`preview_backup` e `import_config`.

## Verificação

| Req. | Evidência |
|---|---|
| R1–R2, R4–R8 | testes de `store.rs` e `settings.rs` |
| R3, R9 | uso real no macOS |
| R10 | testes `broken_vault_is_kept_before_writing`, `unreadable_vault_is_not_overwritten` |
| R5, R7 (revisão 2026-12) | testes `newer_file_is_read_but_not_overwritten`, `unknown_service_kind_and_bad_field_drop_only_themselves`, `duplicate_session_leaves_no_ghost_open_id`, `write_atomic_uses_its_own_temp_and_cleans_up` |
| R11 | teste `backup_with_broken_task_is_refused` |
| R12 | código: `import_config` copia `downloads_dir` da configuração atual (não verificado no app) |
