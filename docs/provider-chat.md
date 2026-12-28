# Chat com o provedor (beta 1)

Este documento descreve o chat da seção **Revisar** que pergunta sobre um projeto ao OpenRouter ou a um modelo deste
computador (Ollama ou LM Studio, veja [Modelos locais](#modelos-locais)). O chat vem **ligado**
desde que o dono testou a chave na janela real (2026-11-18), e pode ser desligado em **Ajustes**.

## Estado

- Padrão: `PROVIDER_CHAT_DEFAULT = true` em `crates/lume-app/src/provider_chat.rs`. A escolha da pessoa fica na chave
  `providerChatEnabled` da tabela `settings` (`"true"` ou `"false"`); sem ela, vale o padrão.
- `provider_chat_status` lê o interruptor; `provider_chat_set_enabled` (`{ enabled }`) troca e responde com o valor salvo.
- Com o interruptor desligado, `provider_chat_send` recusa com `chat-disabled` antes de olhar o projeto, e a linha sobre a
  caixa de pergunta diz "O chat está desligado. Nada é enviado." com o botão **Ligar**.
- A caixa de pergunta aceita texto sempre que há um projeto. O envio só fica disponível com chave, modelo e chat ligado; a
  linha sobre a caixa diz o que falta (chave, modelo, permissão) e oferece o botão que resolve.
- A asserção de compilação em `crates/lume-app/tests/provider_chat_flow.rs` agora fixa o padrão ligado.

## O que uma pergunta envia

Uma pergunta só é enviada se todas as verificações passarem, nesta ordem:

1. o interruptor está ligado;
2. a pergunta tem texto e até 8000 caracteres;
3. o projeto está salvo, disponível e **autorizado** (um projeto restaurado precisa ser escolhido de novo);
4. se algum agente usa o OpenRouter, o projeto tem **consentimento** para ele na versão atual do texto de consentimento;
5. há um **modelo** para pelo menos um dos agentes da pergunta: o do agente, se ele tiver um próprio, ou o modelo
   padrão do projeto. Um agente sem modelo falha sozinho, no seu cartão, e os outros respondem; o mesmo
   vale para um agente cujo provedor local está desligado;
6. se algum agente usa o OpenRouter, há uma **chave** salva no cofre do sistema.

A pergunta tem de 1 a 3 agentes (`MAXIMUM_AGENTS_PER_QUESTION`), cada um uma vez; sem lista, responde o agente do modo. As
verificações 1 a 4 e 6 valem para a pergunta inteira: um projeto sem consentimento recusa todos os agentes, mesmo que só um
deles use o OpenRouter. Só então o projeto é
lido, **uma vez**, e cada agente faz **a sua** chamada, ao mesmo tempo que os outros: o custo multiplica pelo número de agentes.
Um agente não vê a resposta de outro, e nenhum agente chama outro. Cada chamada tem os mesmos limites de contexto e de tamanho de
uma pergunta com um agente. O envio de cada agente contém:

- a pergunta;
- o nome do modelo usado: o do agente, se ele tiver um próprio, ou o do projeto;
- a instrução do agente (até 4 KiB, como texto), no início do prompt de sistema, seguida das regras fixas do modo do agente
  que o shell acrescenta. A instrução não altera o que o chat pode fazer;
- a árvore do projeto (só nomes e tamanhos, até 2.000 arquivos, sem os sensíveis e os ignorados), sempre;
- o texto dos arquivos do **plano de contexto** (`lume-app/src/context_files.rs`). Sem escolha da pessoa, é automático: todas
  as pastas, respeitando os `.gitignore` do projeto; ficam de fora as pastas de dependência e build (`node_modules`, `target`,
  `dist`, `build`, `vendor`, `.venv`…), lockfiles, minificados, mapas e gerados, binários e imagens, os nomes sensíveis
  (sempre) e arquivos acima de 64 KiB. A ordem é: README e manifestos, pontos de entrada, arquivos citados na pergunta, os 20
  modificados mais recentemente e o resto do menor para o maior. Entra o que couber no orçamento: 60% do contexto do menor
  modelo entre os agentes (32k tokens quando o modelo não está na lista), estimado a 4 bytes por token, menos a árvore, e nunca
  mais de 2 MiB por pedido. Com "Escolher arquivos", a escolha vira o contexto do projeto até "Automático", sob o mesmo
  orçamento. Só UTF-8 é lido; links simbólicos não são seguidos. O compositor mostra "Contexto: N arquivos · ~X mil tokens · de
  Y mil do modelo" (multiplicado pelos agentes quando há mais de um) e "Ver lista" mostra o que entrou e o que ficou de fora,
  com o motivo. O consentimento do projeto é da versão `openrouter-v3`, e mostra esses números antes do aceite.

A chave é lida no processo principal e vai no cabeçalho `Authorization` da chamada ao OpenRouter, e só dela. Ela não entra no corpo, nos eventos
enviados à interface, nos erros nem nos logs.

## Modelos locais

Em **Ajustes › Modelo local** a pessoa liga o Ollama (`127.0.0.1:11434`) ou o LM Studio (`127.0.0.1:1234`). Os dois começam
desligados. Ligar já testa a conexão: o Lume lê a lista de modelos do servidor e mostra "Conectado · N modelos", ou o motivo da
falha. Um modelo local pode ser o padrão do projeto ou o de um agente, e responde no mesmo fluxo de eventos.

- Uma pergunta só para modelos locais não pede consentimento nem chave, e não lê a lista do OpenRouter: nada sai do
  computador. A linha do contexto diz o destino ("para Ollama, neste computador"), e o cartão de permissão só aparece quando
  algum agente usa o OpenRouter. A análise de Sugestões e **Gerar alteração** seguem as mesmas regras.
- O modelo é escrito `preset@modelo` (`ollama@llama3.2:3b`) no pedido da janela e no agente. No vínculo do projeto, o provedor é
  o preset. Um identificador sem `@` continua sendo do OpenRouter.
- Modelos em nuvem do Ollama (`:cloud`, `-cloud`) ficam de fora: eles levariam o projeto para fora do computador.
- O Lume não sabe a janela de contexto de um modelo local e conta com 32 mil tokens. A API compatível do Ollama não permite
  definir esse tamanho no pedido; se o servidor estiver configurado com menos, ele pode cortar o contexto sem avisar.
- Desligar o provedor guarda a escolha do modelo. Enquanto ele está desligado, a pergunta é recusada com `local-provider-off`.
- A política de rede está em [provider-allowlist-design.md](provider-allowlist-design.md), seção 13.2.

## Somente leitura

O chat não executa comandos e não escreve arquivos do projeto. Em **Revisar**, a resposta é só texto e achados: nada fica
pendente. Em **Construir** e **Documentar**, os blocos de uma resposta completa viram alterações pendentes, sob a regra do modo;
cada uma espera a aprovação da pessoa, e nada é gravado antes disso. Numa pergunta
com vários agentes, cada resposta passa pela regra do **seu** agente (Revisão não registra nada, Documentação só `.md`,
Construção propõe), e cada alteração pendente guarda o agente que a propôs (`agent` no diário de alterações). Se dois agentes
propõem o mesmo arquivo, as duas alterações ficam pendentes; a segunda aprovação encontra o arquivo mudado e é recusada como
conflito, como já acontecia. Os achados continuam só da Revisão e passam pela deduplicação de Sugestões.

A resposta é mostrada na tela. Ela só é guardada quando a
pessoa clica em **Salvar resposta**, que cria (ou reaproveita, por projeto) uma conversa com `conversations_create` e
grava o texto da resposta com `ai_save_assistant`. A pergunta não é guardada por esse caminho. Com vários agentes, um só
**Salvar respostas** grava uma mensagem: o texto de cada resposta completa sob o nome do seu agente, e, nos metadados,
`{ agents: [{ mode, name, model, answer }] }`, cada resposta à parte. A interface ainda não reabre uma conversa salva.

## Comandos

| Comando | Entrada | Resposta |
| --- | --- | --- |
| `provider_chat_status` | nenhuma | `{ enabled }`; `false` nesta versão |
| `provider_chat_send` | `{ input: { workspace, question, mode, agents? }, onEvent }`, com `mode` `review`, `build` ou `docs` e `agents` uma lista de 1 a 3 desses, sem repetição | nada, quando as chamadas começaram; os eventos chegam no canal |
| `provider_chat_cancel` | nenhuma | nada |
| `local_providers_list` | nenhuma | `[{ preset, name, address, enabled }]` |
| `local_provider_set_enabled` | `{ input: { preset, enabled } }`, com `preset` `ollama` ou `lm-studio` | a lista, como ficou salva |
| `local_provider_models` | `{ input: { preset } }` | `[{ id, name }]`, com `id` no formato `preset@modelo` |

Cada evento do canal traz `agent` (o modo do agente da resposta) e o seu `kind`. Os eventos são `agent` (com `name` e `model`), `delta` (com `text`), `proposed` (com `changes`, `refused` e `notice`), `findings`, `done` e `failed` (com `code`). Uma chamada termina com exatamente um
`done` ou um `failed`, salvo cancelamento; a falha de um agente não encerra os outros. Uma resposta cancelada não envia mais
eventos, e o cancelamento para todos os agentes da pergunta. Só uma pergunta roda por vez, enquanto qualquer agente dela
responde; uma segunda recebe `chat-busy`.

## Limites e falhas

- Pergunta: 8000 caracteres.
- Evento do fluxo: 64 KiB. Resposta completa: 64 KiB de caracteres.
- Tempo: conexão, leitura e total com limites. Um fluxo parado por 90 segundos é interrompido, e uma chamada inteira tem até
  5 minutos, para modelos lentos. Uma chamada que falha antes de chegar qualquer texto (tempo esgotado, fluxo cortado, conexão
  perdida, provedor indisponível) é repetida uma vez, automaticamente. Depois que o texto começa a chegar, nada é repetido.
- Resposta incompleta: tempo esgotado, fluxo cortado ou um bloco `lume-change` que não fechou. O cartão do agente diz "Resposta
  incompleta. O provedor demorou ou cortou." e oferece **Tentar de novo**, que pergunta de novo só àquele agente. Uma resposta
  incompleta não cria alteração nem achado, nem dos blocos completos que vieram antes do corte.
- Versões: todo agente recebe, nas regras fixas do shell, que o conhecimento do modelo pode estar desatualizado e que uma versão
  desconhecida não deve ser dada como inexistente (`lume_core::agents::VERSION_RULE`). Um achado que se apoia em "versão
  inexistente" recebe o selo "Afirmação externa, não verificada", e a sua severidade fica em no máximo baixa (média, se houver
  evidência conferida no disco).
- Redirecionamentos são recusados, e o endereço é fixado aos endereços aprovados pela política de rede.
- Sem proxy do sistema (`no_proxy`); o atualizador habilita proxy no workspace, e o chat não herda isso.
- Falhas de texto fixo: `provider-unauthorized`, `provider-rate-limited`, `provider-unavailable`, `timeout`,
  `stream-truncated`, `stream-malformed`, `response-too-large`, `provider-error`, `provider-rejected`, `transport`. De um modelo local: `local-unreachable`,
  `local-refused` e `local-provider-off`. Nenhum
  texto do provedor é mostrado; cada falha diz que nada foi salvo.

## Interface

A conversa fica em **Revisar**. Em **Construir** e **Documentar**, o botão de conversa na barra superior abre a mesma conversa, com o agente desse modo. O nome do agente e o modelo aparecem no cabeçalho de cada resposta. A resposta chega em ordem mesmo quando os eventos chegam fora
de ordem (a interface reordena pelo índice). Cancelar mantém o texto já recebido, não o salva, e ignora o que chegar depois.

## Testes

- `crates/lume-app/tests/provider_chat_flow.rs`: ordem das verificações, interruptor, contexto (sensíveis, subpastas,
  binários e limite de tamanho), corpo sem chave, streaming, truncamento, JSON inválido, redirecionamento, IP privado, erro
  sem chave, cancelamento e exclusão mútua.
- `crates/lume-app/tests/provider_transport.rs`: transporte contra servidor de loopback (19 testes).
- `crates/lume-app/tests/local_provider.rs`: provedores locais contra um servidor de loopback: configuração salva, linha
  adulterada, chamada sem `Authorization`, redirecionamento, consentimento e chave só quando há OpenRouter, e a ACL.
- `crates/lume-app/tests/mode_permissions.rs`: uma regra de permissão por modo (Revisar não grava; Documentar só aceita Markdown; Construir mantém as recusas de caminho).
- `crates/lume-ui/src/chat.rs`: sessão de uma pergunta, execuções antigas, cancelamento e salvamento (testes nativos).
- `scripts/check-shell-ui.mjs`: cenário `chat-off-by-default` e cinco cenários com o canal simulado (ordem, salvamento,
  cancelamento, recusa e falha).

**Não verificado:** uma chamada real ao OpenRouter, ao Ollama ou ao LM Studio. Todos os testes usam servidor de loopback. Também não foi verificado no
Windows nem no macOS.

## O que ainda falta verificar

1. Uma chamada real com chave de teste em Windows e macOS (o dono testou a chave no Linux).
