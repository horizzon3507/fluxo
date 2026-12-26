# fluxer-red

Um cliente multiplataforma para o [Fluxer](https://fluxer.com), não oficial. Em desenvolvimento: por enquanto ele entra na sua conta e mostra as comunidades, os canais e as mensagens, que chegam ao vivo. Dá para escrever, ver imagens e mandar arquivos, e ele avisa do que você não leu. Também mostra reações, quem está digitando e quem está no canal.

Nas configurações (`⌘,` ou `Ctrl+,`) dá para mudar o tema, o tamanho da fonte, o espaço entre as mensagens e as notificações. As escolhas ficam no arquivo `settings.json`, na pasta de configurações do seu usuário.

| Pasta | O que tem |
|---|---|
| `blood/core` | O núcleo, em [Blood](https://github.com/anomalyco/blood) |
| `crates/fluxer-red-core` | A ponte segura entre Rust e o núcleo |
| `crates/fluxer-red-net` | O cliente HTTP e a conexão ao vivo com o Fluxer |
| `crates/fluxer-red-mock` | Uma instância local, para testes |
| `crates/fluxer-red` | O app, em [Rune](https://github.com/anomalyco/rune) e `rune-kit` |

Rede, TLS e o token ficam em Rust, porque o TLS do Blood ainda não foi auditado.

## Compilar

Você precisa do Rust (o `rustup` instala a versão certa), do Clang 16 ou mais novo e do Blood na versão de [`.blood-version`](.blood-version). No Linux, também de `libxkbcommon` e `wayland` com os arquivos de desenvolvimento. No Linux e no macOS:

```sh
curl -fsSLO "https://raw.githubusercontent.com/anomalyco/blood/v$(cat .blood-version)/tools/install/install.sh"
sh install.sh --version "$(cat .blood-version)"
cargo run -p fluxer-red
```

Se o `clang` padrão for antigo, aponte `BLOOD_CC` para outro, como `BLOOD_CC=clang-18`.

No macOS, só funciona em Apple Silicon, a partir do macOS 15. No Windows, você também precisa do Visual Studio Build Tools com C++ e do LLVM no `PATH`, e o Blood se instala pelo `install.ps1` da mesma pasta. O núcleo vira a `fluxer_red_blood.dll`, que precisa ficar ao lado do `fluxer-red.exe`.

## Empacotar

Instale a ferramenta do Rune na mesma versão que o app usa e rode o script do seu sistema. O resultado fica em `target/bundle`:

```sh
cargo install --locked --git https://github.com/anomalyco/rune --rev "$(sed -n 's/^rune = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)" rune-cli
./packaging/linux.sh
```

| Sistema | Script | Pacotes | Para remover |
|---|---|---|---|
| Linux | `packaging/linux.sh` | `.deb` e `.tar.gz` | `sudo apt remove fluxer-red` |
| Arch Linux | `makepkg -si` em `packaging/aur` | `fluxer-red-git` | `sudo pacman -R fluxer-red-git` |
| Windows | `packaging/windows.ps1` | instalador e `.zip` | Configurações > Aplicativos |
| macOS | `packaging/macos.sh` | `.dmg` | Mova o app para o Lixo |

No Arch, `packaging/aur-bin` instala o `.tar.gz` já compilado em vez de compilar. Essa receita só funciona quando houver uma versão publicada no GitHub.

Os pacotes não têm assinatura paga, então o Windows e o macOS avisam antes de abrir uma cópia baixada. No macOS, libere em Ajustes > Privacidade e Segurança. Nenhum pacote é publicado ainda.

## Testar

```sh
(cd blood/core && ~/.blood/bin/blood check . && ~/.blood/bin/blood lint . && ~/.blood/bin/blood test .)
cargo test --workspace
cargo run -p fluxer-red --features tooling -- --snap out/start.png --scene signed-out --theme dark --scale 2
```

Para usar o app sem uma conta, abra a instância local em um terminal e o app em outro:

```sh
cargo run -p fluxer-red-mock
FLUXER_RED_INSTANCE=http://127.0.0.1:4780 cargo run -p fluxer-red
```

Para ver uma mensagem chegar ao vivo, entre no app e mande uma pela instância local:

```sh
curl http://127.0.0.1:4780/api/v1/channels/102/messages -H "Authorization: flx_mock_1" \
  -d '{"content": "Oi, **Marina**", "author": {"id": "2", "username": "bia", "global_name": "Bia"}}'
```

Para mudar quem aparece na lista de pessoas, ou o status de alguém:

```sh
curl -X PUT http://127.0.0.1:4780/api/v1/people/2 -H "Authorization: flx_mock_1" \
  -d '{"name": "Bia", "status": "dnd"}'
```

Licença: [AGPL-3.0-or-later](LICENSE).
