# Compatibilidade

[English](compatibility.md)

## Plataformas

| Plataforma | Mínimo | Instalador | Webview |
| --- | --- | --- | --- |
| Windows | Windows 10, x64 | NSIS | Runtime WebView2 (parte do Windows 10 1803 em diante) |
| macOS | 10.15 (Catalina) | `.dmg`, Apple silicon e Intel | WKWebView |
| Linux | Ubuntu 22.04 ou equivalente, x86_64 | `.deb`, AppImage, `tar.gz` | WebKitGTK 4.1 |

Os mínimos são decisões do projeto. O CI compila e testa nos runners atuais do GitHub, não na versão mais antiga de cada
sistema, e nenhum job abre uma janela. A janela só foi usada no Linux.

## Provedor de IA

OpenRouter, por HTTPS, com a sua chave. Ainda não há suporte a modelos locais nem a outro provedor.

## Rollback de arquivos

O "Desfazer" de Construir e Documentar usa o worker de rollback ([contrato](native-rollback-v1.md),
[backends](rust-native-rollback-backends.md)), que guarda o arquivo substituído no projeto em vez de gravar por cima dele.

| Onde | Desfazer protegido |
| --- | --- |
| Linux, `tar.gz` portátil ou compilado do código, projeto em tmpfs, ext4 ou Btrfs local | Sim |
| Linux, `.deb` ou AppImage | Não: o worker ainda não está nesses pacotes |
| Linux, outro sistema de arquivos | Não |
| macOS e Windows | Não: os backends existem e passam nos testes no CI, mas o aplicativo ainda não os oferece |

Onde ele não está disponível, o aplicativo avisa e oferece o desfazer sem proteção como uma escolha separada.

## Desenvolvimento

Rust 1.97.1 com `wasm32-unknown-unknown`, trunk 0.22.1, Node.js 24 e npm 11.
