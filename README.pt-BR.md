# Lume

[English](README.md)

O Lume é um espaço de trabalho de engenharia que roda no seu computador. Ele coordena você, um provedor de IA que você
escolhe e o estado de um projeto de software real. Você pergunta; o assistente explica e propõe; nada é gravado no projeto
até você aprovar.

É software livre (veja [LICENSE](LICENSE)), não exige conta de fornecedor além da sua própria chave do provedor, e é uma
beta.

## O que faz

- **Revisar.** Pergunte sobre um projeto. Até três agentes respondem, cada um com sua instrução e seu modelo. As respostas
  são desenhadas como Markdown sem HTML. Problemas concretos ficam em Sugestões, com a evidência que o shell achou no disco.
- **Construir e Documentar.** Uma resposta pode propor alterações de arquivos. Cada uma espera a sua aprovação, e uma
  alteração aplicada pode ser desfeita. Documentar só aceita arquivos Markdown.
- **Ajustes.** A chave do provedor, a permissão e o modelo de cada projeto, os agentes, o tema.

O que sai do seu computador: com o seu consentimento por projeto, os nomes e tamanhos dos arquivos e o texto dos arquivos
escolhidos como contexto vão para o OpenRouter junto com a pergunta. Arquivos que parecem sensíveis e os que o seu
`.gitignore` exclui nunca são enviados. A interface mostra o plano antes de você perguntar.

O que ainda não faz: outros provedores ou modelos locais, comandos ou ferramentas executados pelo assistente, listar as
conversas salvas e se atualizar sozinho.

## Instalar

> **Os instaladores não são assinados pelo sistema operacional.** Windows e macOS avisam antes da primeira abertura. Confira
> antes o SHA256 do arquivo: é a única prova de que o arquivo é o que o projeto gerou.

Os arquivos vêm da [página de releases](https://github.com/gustavomfg/Lume/releases) ou de uma execução do workflow
`build-installers`. A 0.1.0 publicada tem arquivos e aplicativo com um nome anterior; os nomes abaixo valem a partir da
próxima versão.

```bash
sha256sum --ignore-missing -c SHA256SUMS      # Linux
shasum -a 256 --ignore-missing -c SHA256SUMS  # macOS
```

```powershell
Get-FileHash .\Lume_<versão>_x64-setup.exe -Algorithm SHA256   # Windows: compare com SHA256SUMS
```

| Sistema | Arquivo | Como |
| --- | --- | --- |
| Debian, Ubuntu 22.04 ou mais novo | `Lume_<versão>_amd64.deb` | `sudo apt install ./Lume_<versão>_amd64.deb` |
| Outro Linux | `Lume_<versão>_linux-x86_64.tar.gz` | Instale `webkit2gtk-4.1` e `gtk3`, extraia, rode `./lume` |
| Outro Linux | `Lume_<versão>_amd64.AppImage` | `chmod +x` e rode. Lento onde o WebKit embutido não tem aceleração |
| Windows 10 ou mais novo | `Lume_<versão>_x64-setup.exe` | SmartScreen: **Mais informações**, depois **Executar assim mesmo** |
| macOS 10.15 ou mais novo | `.dmg`, `aarch64` ou `x64` | Arraste para Aplicativos, clique com o botão direito, **Abrir** |

Se o macOS ainda recusar: `xattr -dr com.apple.quarantine /Applications/Lume.app`.

## Compilar

Você precisa do Rust (fixado em `rust-toolchain.toml`), do trunk 0.22.1, do Node.js 24 com npm 11 e, no Linux, dos pacotes do
Tauri: `build-essential`, `libssl-dev`, `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libxdo-dev`, `librsvg2-dev`,
`libayatana-appindicator3-dev`.

```bash
cargo install --locked trunk@0.22.1
npm ci
node scripts/run-rust-shell.mjs dev --data-dir <pasta temporária vazia>
```

Mais em [Rodar o shell localmente](docs/rust-shell.md). As checagens que uma mudança precisa passar estão em
[CONTRIBUTING.pt-BR.md](CONTRIBUTING.pt-BR.md).

## Como é feito

| Caminho | Responsabilidade |
| --- | --- |
| `crates/lume-app` | Shell Tauri 2: comandos, checagens de acesso, transporte do provedor, alterações de arquivos |
| `crates/lume-ui` | Interface: Leptos, WebAssembly |
| `crates/lume-core` | Contratos, regras e limites, sem E/S |
| `crates/lume-db` | SQLite: esquema, repositórios, backup, recuperação |
| `crates/lume-secrets` | Cofre de credenciais cifrado |
| `crates/lume-native` | Worker de rollback de arquivos, ainda não usado pelo shell |

As chaves dos provedores ficam cifradas no disco sob uma chave mestra guardada pelo sistema operacional, ou em um arquivo
privado num Unix sem chaveiro funcionando. Elas nunca chegam à interface nem aos logs. O banco não é cifrado; no Unix só o seu
usuário consegue lê-lo, e no Windows ele tem as permissões da pasta.

## Documentação

[Índice](docs/README.pt-BR.md) · [Arquitetura](docs/architecture.md) · [Banco de dados](docs/database.md) ·
[Compatibilidade](docs/compatibility.pt-BR.md) · [Estado e revisões de segurança](docs/status.md) ·
[Política de segurança](SECURITY.pt-BR.md) · [Mudanças](CHANGELOG.md)
