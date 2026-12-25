# Rustps2

Emulador de PS2 nativo para Linux em Rust (MVP). Estrutura inspirada no pacote `NFSC`, com configuracao e mapa de controle em TOML.

## Estado atual (MVP)

- Identificacao de ISO9660 (`.iso` ou `.zip` com `.iso`, sem extrair): volume, tamanho, `SYSTEM.CNF`, serial e `BOOT2`.
- Configuracao em `config.toml`.
- Leitura de controle PS2 via evdev (`/dev/input/event*`), com calibração por blocos (`pad block left-analog` etc.) e passo a passo (`pad start` + `pad capture <campo>` + `pad finish`), salva em `config/controlmap.toml` (TOML) com log em `config/calibration.log` e exportação para linha `gamecontrollerdb.txt`.
- `run` integra configuracao, ISO e leitura do controle. **O nucleo de emulacao (EE/IOP/VU/GS/SPU2) ainda nao foi implementado.**

## Comandos

```bash
cargo build --release

./target/release/rustps2 info "/home/ftn/Downloads/Fast and the Furious The (Europe).zip"
./target/release/rustps2 pad list
./target/release/rustps2 pad layout
./target/release/rustps2 pad start
./target/release/rustps2 pad block left-analog   # sequencia: LUp, LDown, LRight, LLeft, L3
./target/release/rustps2 pad block right-analog  # sequencia: RUp, RDown, RRight, RLeft, R3
./target/release/rustps2 pad block dpad
./target/release/rustps2 pad block face
./target/release/rustps2 pad block system
./target/release/rustps2 pad finish
# ou, se quiser fazer tudo seguido no terminal:
./target/release/rustps2 pad calibrate
./target/release/rustps2 pad test
./target/release/rustps2 pad export-sdl
./target/release/rustps2 run "/home/ftn/Downloads/Fast and the Furious The (Europe).zip"
```

## Estrutura

```
config.toml              configuracao geral (BIOS, graficos, caminho do mapa)
config/controlmap.toml   mapa do controle PS2 (gerado por 'pad calibrate')
bios/                    BIOS do seu proprio console (nao incluida)
iso/                     ISOs dos jogos (nao incluidas)
src/iso.rs               leitor ISO9660
src/config.rs            TOML + tipos do mapa PS2
src/pad/evdev.rs         leitura de eventos do Linux
src/pad/calibrate.rs     assistente de mapeamento
src/pad/mod.rs           CLI do subsystem de controle
```
