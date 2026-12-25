//! Subsystem de controle: listagem, teste ao vivo, calibração e exportação SDL.

pub mod calibrate;
pub mod evdev;

use crate::config::{Binding, ControlMap, CONTROL_MAP_PATH};
use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
pub struct PadArgs {
    #[command(subcommand)]
    pub command: PadCommand,
}

#[derive(Subcommand)]
pub enum PadCommand {
    /// Lista controles conectados (evdev)
    List,
    /// Mostra ao vivo os botões/eixos mapeados no padrao PS2
    Test {
        #[arg(long)]
        device: Option<String>,
    },
    /// Mostra eventos brutos do evdev (diagnostico)
    Raw {
        #[arg(long)]
        device: Option<String>,
    },
    /// Inicia uma sessao de calibracao passo a passo
    Start {
        #[arg(long)]
        device: Option<String>,
    },
    /// Captura um campo especifico (ex.: 'rustps2 pad capture Cross')
    Capture {
        field: String,
        #[arg(long)]
        device: Option<String>,
    },
    /// Captura um bloco inteiro em sequencia (left-analog, right-analog, dpad, face, system)
    Block {
        name: String,
        #[arg(long)]
        device: Option<String>,
    },
    /// Finaliza a calibracao e salva config/controlmap.toml
    Finish {
        #[arg(long)]
        out: Option<String>,
    },
    /// Calibra todos os campos seguidos no proprio terminal
    Calibrate {
        #[arg(long)]
        device: Option<String>,
        #[arg(long)]
        out: Option<String>,
    },
    /// Mostra os campos do mapa PS2
    Layout,
    /// Gera uma linha gamecontrollerdb.txt compativel com SDL/PCSX2
    ExportSdl {
        #[arg(long, default_value = CONTROL_MAP_PATH)]
        map: String,
    },
}

pub fn run(args: PadArgs) -> Result<()> {
    match args.command {
        PadCommand::List => {
            let devices = evdev::list_devices()?;
            if devices.is_empty() {
                println!("Nenhum controle encontrado.");
            }
            for d in devices {
                println!(
                    "{} | {:04x}:{:04x} | SDL {} | {} botoes, {} eixos | {}",
                    d.path.display(), d.vendor_id, d.product_id, d.device_info().guid,
                    d.keys.len(), d.axes.len(), d.name
                );
            }
        }
        PadCommand::Test { device } => test(device.as_deref())?,
        PadCommand::Raw { device } => raw(device.as_deref())?,
        PadCommand::Start { device } => calibrate::start(device.as_deref())?,
        PadCommand::Capture { field, device } => calibrate::capture(&field, device.as_deref())?,
        PadCommand::Block { name, device } => calibrate::block(&name, device.as_deref())?,
        PadCommand::Finish { out } => calibrate::finish(out.as_deref())?,
        PadCommand::Calibrate { device, out } => calibrate::calibrate(device.as_deref(), out.as_deref())?,
        PadCommand::Layout => calibrate::print_layout(),
        PadCommand::ExportSdl { map } => export_sdl(&map)?,
    }
    Ok(())
}

fn raw(hint: Option<&str>) -> Result<()> {
    use ::evdev::EventType;
    let (pad, mut dev) = evdev::open(hint)?;
    println!("Eventos brutos de {} | botoes: {:?} | eixos: {:?}",
        pad.name, pad.keys, pad.axes);
    println!("Limites dos eixos: {:?}", pad.axis_limits);
    println!("Pressione botoes / mova eixos. Ctrl+C para sair.");
    for evt in dev.fetch_events()? {
        let t = evt.event_type();
        if t == EventType::KEY || t == EventType::ABSOLUTE {
            println!("type={:?} code=0x{:04x} value={}", t, evt.code(), evt.value());
        }
    }
    Ok(())
}

fn test(hint: Option<&str>) -> Result<()> {
    let map = ControlMap::load(CONTROL_MAP_PATH)?;
    calibrate::check_missing(&map)?;
    let (pad, mut dev) = evdev::open(hint)?;
    println!("Lendo {} com mapa de {}:{}", pad.name, map.device.vendor_id, map.device.product_id);
    println!("Aperte botoes ou mova os analogicos. Ctrl+C para sair.");

    loop {
        if let Some(input) = evdev::next_input(&mut dev, &pad, map.settings.axis_threshold)? {
            let names = find_names(&map, input.binding);
            if names.is_empty() {
                continue;
            }
            let state = if input.pressed { "PRESS" } else { "RELEASE" };
            println!("{state:7} {:8.2}  {}", input.normalized, names.join(", "));
        }
    }
}

fn find_names(map: &ControlMap, binding: Binding) -> Vec<String> {
    let encoded = binding.encode();
    let mut out: Vec<String> = map
        .buttons
        .iter()
        .filter(|(_, v)| **v == encoded)
        .map(|(k, _)| k.clone())
        .collect();
    out.extend(
        map.axes
            .iter()
            .filter(|(_, v)| **v == encoded)
            .map(|(k, _)| k.clone()),
    );
    out
}

fn sdl_button_name(field: &str) -> Option<&'static str> {
    Some(match field {
        "Triangle" => "y", "Circle" => "b", "Cross" => "a", "Square" => "x",
        "Select" => "back", "Start" => "start",
        "L1" => "leftshoulder", "R1" => "rightshoulder",
        "L2" => "lefttrigger", "R2" => "righttrigger",
        "L3" => "leftstick", "R3" => "rightstick",
        "Up" => "dpup", "Right" => "dpright", "Down" => "dpdown", "Left" => "dpleft",
        _ => return None,
    })
}

/// Converte codigos evdev para os indices de botao/eixo que o SDL usa no Linux.
fn encode_sdl(binding: Binding, pad: &evdev::PadDevice) -> String {
    match binding {
        Binding::Key(code) => {
            let idx = pad.keys.iter().position(|&k| k == code).unwrap_or(code as usize);
            format!("b{idx}")
        }
        Binding::Axis(code, dir) if (0x10..=0x13).contains(&code) => {
            let bit = match (code - 0x10, dir) {
                (0, 1) => 2,   // HAT0X +1 -> direita
                (0, -1) => 8,  // HAT0X -1 -> esquerda
                (1, 1) => 4,   // HAT0Y +1 -> baixo
                (1, -1) => 1,  // HAT0Y -1 -> cima
                _ => return format!("h0.{code:x}"),
            };
            format!("h0.{bit}")
        }
        Binding::Axis(code, dir) => {
            let idx = pad.axes.iter().position(|&a| a == code).unwrap_or(code as usize);
            format!("{}a{idx}", if dir < 0 { "-" } else { "" })
        }
    }
}

fn export_sdl(path: &str) -> Result<()> {
    let map = ControlMap::load(path)?;
    calibrate::check_missing(&map)?;
    let (pad, _dev) = evdev::open(Some(&map.device.event_path))?;
    let mut parts = vec![map.device.guid.clone(), map.device.name.clone()];
    for field in crate::config::PS2_BUTTONS {
        if let (Some(sdl), Some(bind)) = (sdl_button_name(field), map.button(field)) {
            parts.push(format!("{sdl}:{}", encode_sdl(bind, &pad)));
        }
    }
    for (sdl, positive_field) in [
        ("leftx", "LRight"), ("lefty", "LDown"),
        ("rightx", "RRight"), ("righty", "RDown"),
    ] {
        if let Some(bind) = map.axis(positive_field) {
            parts.push(format!("{sdl}:{}", encode_sdl(bind, &pad)));
        }
    }
    parts.push("platform:Linux".to_string());
    println!("{}", parts.join(","));
    Ok(())
}
