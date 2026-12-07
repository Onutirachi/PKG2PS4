# PKG2PS4

Envia PKGs do PC para um PS4 com GoldHEN e instala direto, pela rede local. Sem pendrive, sem copiar
arquivos para o console antes: o PS4 baixa o PKG do PC e instala na hora.

- **Biblioteca**: aponte as pastas onde ficam seus PKGs. Cada jogo aparece com ícone e nome, como na
  tela do PS4, junto com seus updates e DLCs.
- **No PS4**: mostra o que já está instalado (armazenamento interno e HD externo), a versão de cada
  item e o espaço livre. A biblioteca marca o que já está instalado ou é mais novo.
- **Fila**: escolha vários PKGs e eles são instalados em ordem (jogo, depois update, depois DLC).
  O progresso fica salvo: dá para fechar a página ou reiniciar o programa e continuar de onde parou.
- Jogos, updates, DLCs e DLCs só de licença; PKG dividido em partes (`_0`, `_1`…).
- Interface em português e inglês.

## Requisitos

- PS4 com **GoldHEN** (testado no 2.4b18, firmware 11.00), com o **BinLoader** e o **FTP** ligados
  nas configurações do GoldHEN.
- PC com **Windows** ou **Linux** (x86_64) na mesma rede que o console. Cabo ou Wi-Fi 5 GHz no PS4
  dão a melhor velocidade.

## Como usar

1. Baixe o pacote do seu sistema e extraia em qualquer pasta.
2. Abra o `pkg2ps4` (no Windows, `pkg2ps4.exe` com duplo clique). O navegador abre na interface,
   em `http://127.0.0.1:12870`. A janela do programa precisa ficar aberta enquanto você usa:
   fechar a janela encerra o PKG2PS4.
3. Em **Configurações**, informe o IP do PS4 (ou escolha o console encontrado na rede) e use
   **Testar conexão**.
4. Em **Biblioteca**, adicione as pastas dos seus PKGs, marque o que quer instalar e envie para a fila.

Não é preciso enviar nada ao PS4 antes: na primeira instalação o PKG2PS4 envia o próprio payload ao
BinLoader do GoldHEN. O console mostra uma notificação ao carregar o payload e ao começar e terminar
cada instalação.

Se o programa já estiver aberto, abri-lo de novo só abre a interface no navegador.

### Firewall e portas

| Porta | Onde | Para quê |
|-------|------|----------|
| 12860 TCP | PC | o PS4 baixa os PKGs daqui (precisa estar liberada para a rede local) |
| 12870 TCP | PC | interface no navegador (só neste PC; o acesso por outros aparelhos se liga nas Configurações) |
| 12850 TCP | PS4 | payload do PKG2PS4 |
| 9090 / 9020 TCP | PS4 | BinLoader do GoldHEN |
| 2121 TCP | PS4 | FTP do GoldHEN (lista o que está instalado) |

No Windows, na primeira vez, o firewall pergunta se o `pkg2ps4.exe` pode usar a rede: permita em
**redes privadas**. Sem isso o console não consegue baixar os PKGs.

### Dados

Fila, biblioteca, configurações e cache de ícones ficam em `%APPDATA%\pkg2ps4` (Windows) ou
`~/.local/share/pkg2ps4` (Linux). Apagar a pasta volta tudo ao zero. Os seus PKGs nunca são alterados.

### Linha de comando

Sem argumentos, o programa abre o servidor e a interface. Há também comandos para uso avulso e
diagnóstico (`pkg2ps4 --help` e `pkg2ps4 <comando> --help` mostram todas as opções):

| Comando | O que faz |
|---------|-----------|
| `serve` | servidor e interface, com opções (`--ip`, `--data`, `--ui-port`, `--file-port`, `--no-browser`) |
| `inspect <pkg>…` | mostra os metadados de PKGs (`--json`, `--sfo`, `--icons <pasta>`) |
| `library <pasta>…` | varre pastas como a biblioteca faz |
| `install --ip <ip> <pkg>` | instala um PKG sem a interface |
| `installed --ip <ip>` | lista o que está instalado no console |
| `discover` | procura consoles PS4 na rede |
| `payload send/health/stop/info --ip <ip>` | controla o payload no console |
| `ftp --ip <ip> ls/size/get` | lê o FTP do GoldHEN (só leitura) |

## Compilar

### Programa do PC

Precisa de Rust 1.92 ou mais novo.

```sh
cd pc
cargo build --release      # executável em pc/target/release/pkg2ps4(.exe)
cargo test                 # testes
```

No Windows o build usa o toolchain MSVC e o `rc.exe` do Windows SDK (vem com o Visual Studio Build
Tools) para embutir o ícone. A interface web e o payload ficam embutidos no executável: não há outros
arquivos para distribuir.

Os pacotes de release saem de `scripts/release.sh` (Git Bash no Windows): compila o Windows na própria
máquina e o Linux numa máquina Linux por SSH, com o alvo `x86_64-unknown-linux-musl` (binário estático,
roda em qualquer distro), e grava os dois em `dist/`.

### Payload do PS4

O payload (`payload/`, em C) compila no Linux com gcc e o
[ps4-payload-sdk](https://github.com/Scene-Collective/ps4-payload-sdk) (baixado e compilado na primeira
vez, numa versão fixa):

```sh
bash payload/build.sh            # no Linux
bash payload/build-remote.sh     # no Windows (Git Bash), compilando numa máquina Linux por SSH
```

O `build-remote.sh` copia o `.bin` para `pc/crates/ps4/payload/`, com a versão e o hash que os testes
conferem. O executável do PC embute esse arquivo.

## Estrutura

- `pc/` — programa do PC em Rust (axum + tokio): `app` (executável), `crates/pkg` (leitura de PKG e
  PARAM.SFO), `crates/ps4` (payload, BinLoader, FTP, descoberta), `crates/server` (fila, biblioteca,
  API e interface em `ui/`), `crates/text` (mensagens em português e inglês).
- `payload/` — payload do PS4 que expõe a API de instalação no console.
- `specs/` — especificações, decisões e tarefas do projeto.

## Créditos

- [PS4-rPKG](https://github.com/neeitr0n/ps4-rpkg) (MIT), de neeitr0n, foi a referência para o fluxo de
  instalação remota. O payload do PKG2PS4 é próprio; nenhum binário de terceiros é distribuído.
- [GoldHEN](https://github.com/GoldHEN/GoldHEN) e o
  [ps4-payload-sdk](https://github.com/Scene-Collective/ps4-payload-sdk).
- Fontes [IBM Plex](https://github.com/IBM/plex) (SIL Open Font License, em
  `pc/crates/server/ui/fonts/OFL.txt`).

## Licença

[MIT](LICENSE).
