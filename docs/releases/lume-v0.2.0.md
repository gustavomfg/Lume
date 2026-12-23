# Lume 0.2.0

[Português do Brasil](#português-do-brasil)

The first release under the name Lume. It is a beta for developers who want to try it on their own projects. The installers
are **not signed by the operating system**: check their SHA256 against `SHA256SUMS`, and see "Install" in the README for the
SmartScreen and Gatekeeper warnings.

## Before you install

- **0.1.0 is not updated.** Lume is another application to the operating system. It installs beside 0.1.0, starts empty and
  asks for the provider key again.
- **Data and backups of 0.1.0 are not read.** Nothing deletes them either.

## What is new

- **Agents.** Each mode has an agent with its own instruction and model, both editable in Ajustes. Up to three agents answer
  one question in parallel.
- **Context.** Every file that fits the model is sent by default, once you allow it for the project. Files that look
  sensitive and files excluded by `.gitignore` are never sent.
- **Vault.** On a system without a credential store, the master key can stay in a local file. A vault that cannot be opened
  can be reset.
- **Database.** A new schema, checked by SQLite: strict tables, closed sets of values and an index for every foreign key.
  A file that is not a Lume database is refused and left as it is.

## Known limitations

- OpenRouter is the only provider. There are no local models.
- The assistant does not run commands. Saved conversations are not listed in the interface.
- Lume does not update itself: install new versions by hand.
- The window has been used on Linux only. On Windows and macOS the application is built and tested in CI, without a window.
- A proposed change replaces the whole file.

---

## Português do Brasil

A primeira versão com o nome Lume. É uma beta para desenvolvedores que querem experimentar nos próprios projetos. Os
instaladores **não são assinados pelo sistema operacional**: confira o SHA256 com o `SHA256SUMS` e veja "Instalar" no
README.pt-BR sobre os avisos do SmartScreen e do Gatekeeper.

### Antes de instalar

- **A 0.1.0 não é atualizada.** Para o sistema operacional, o Lume é outro aplicativo. Ele instala ao lado da 0.1.0, começa
  vazio e pede a chave do provedor de novo.
- **Dados e backups da 0.1.0 não são lidos.** Também não são apagados.

### Novidades

- **Agentes.** Cada modo tem um agente com instrução e modelo próprios, editáveis em Ajustes. Até três agentes respondem a
  mesma pergunta em paralelo.
- **Contexto.** Todo arquivo que cabe no modelo é enviado por padrão, depois que você permite no projeto. Arquivos que
  parecem sensíveis e os excluídos pelo `.gitignore` nunca são enviados.
- **Cofre.** Num sistema sem cofre de credenciais, a chave mestra pode ficar num arquivo local. Um cofre que não abre pode
  ser redefinido.
- **Banco de dados.** Um esquema novo, conferido pelo SQLite: tabelas estritas, conjuntos fechados de valores e índice em
  toda chave estrangeira. Um arquivo que não é um banco do Lume é recusado e fica como está.

### Limitações conhecidas

- O OpenRouter é o único provedor. Não há modelos locais.
- O assistente não roda comandos. As conversas salvas não aparecem listadas na interface.
- O Lume não se atualiza sozinho: instale as novas versões à mão.
- A janela só foi usada no Linux. No Windows e no macOS o aplicativo é compilado e testado no CI, sem janela.
- Uma alteração proposta substitui o arquivo inteiro.
