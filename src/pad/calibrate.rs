//! Assistente interativo de mapeamento do controle PS2, salvo em TOML.
//!
//! Funciona em duas formas:
//! - `pad start` / `pad capture <campo>` / `pad finish`: um passo por chamada,
//!   permitindo guiar o usuario botao a botao, parte por parte.
//! - `pad calibrate`: roda todos os passos seguidos no proprio terminal.

use super::evdev;
use crate::config::{
    Binding, ControlMap, ControlSettings, DeviceInfo, CONTROL_MAP_PATH,
    PS2_AXES, PS2_BUTTONS,
};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};

pub const SESSION_PATH: &str = "config/calibration-session.toml";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationSession {
    pub device: DeviceInfo,
    pub buttons: BTreeMap<String, String>,
    pub axes: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub part: &'static str,
    pub field: &'static str,
    pub prompt: &'static str,
    pub require_axis: bool,
}

pub fn steps() -> Vec<Step> {
    let mut s = Vec::new();
    let parts = [
        ("Parte 1/5 - D-Pad", vec![
            ("Up", "D-Pad Cima"),
            ("Right", "D-Pad Direita"),
            ("Down", "D-Pad Baixo"),
            ("Left", "D-Pad Esquerda"),
        ]),
        ("Parte 2/5 - Botoes de face", vec![
            ("Triangle", "Triangulo"),
            ("Circle", "Circulo"),
            ("Cross", "X (Cross)"),
            ("Square", "Quadrado"),
        ]),
        ("Parte 3/5 - Sistema e ombros", vec![
            ("Select", "Select"),
            ("Start", "Start"),
            ("L1", "L1"),
            ("R1", "R1"),
            ("L2", "L2"),
            ("R2", "R2"),
            ("L3", "L3 (clicar analogico esquerdo)"),
            ("R3", "R3 (clicar analogico direito)"),
        ]),
    ];
    for (part, items) in parts {
        for (field, prompt) in items {
            s.push(Step { part, field, prompt, require_axis: false });
        }
    }
    for (part, items) in [
        ("Parte 4/5 - Analogico esquerdo", vec![
            ("LUp", "Empurre o analogico esquerdo para CIMA"),
            ("LRight", "Empurre o analogico esquerdo para DIREITA"),
            ("LDown", "Empurre o analogico esquerdo para BAIXO"),
            ("LLeft", "Empurre o analogico esquerdo para ESQUERDA"),
        ]),
        ("Parte 5/5 - Analogico direito", vec![
            ("RUp", "Empurre o analogico direito para CIMA"),
            ("RRight", "Empurre o analogico direito para DIREITA"),
            ("RDown", "Empurre o analogico direito para BAIXO"),
            ("RLeft", "Empurre o analogico direito para ESQUERDA"),
        ]),
    ] {
        for (field, prompt) in items {
            s.push(Step { part, field, prompt, require_axis: true });
        }
    }
    s
}

fn load_session() -> Result<CalibrationSession> {
    let text = fs::read_to_string(SESSION_PATH)
        .with_context(|| format!("sessao de calibracao nao encontrada em {SESSION_PATH} (rode 'rustps2 pad start')"))?;
    toml::from_str(&text).context("erro ao ler sessao de calibracao")
}

fn save_session(session: &CalibrationSession) -> Result<()> {
    if let Some(parent) = std::path::Path::new(SESSION_PATH).parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(SESSION_PATH, toml::to_string_pretty(session)?)?;
    Ok(())
}

fn next_step(session: &CalibrationSession) -> Option<Step> {
    steps().into_iter().find(|s| {
        !session.buttons.contains_key(s.field) && !session.axes.contains_key(s.field)
    })
}

fn print_step(step: &Step, index: usize, total: usize) {
    println!("[{index}/{total}] {} -> {}", step.part, step.prompt);
    io::stdout().flush().ok();
}

pub fn start(device_hint: Option<&str>) -> Result<()> {
    let (pad, _dev) = evdev::open(device_hint)?;
    let session = CalibrationSession {
        device: pad.device_info(),
        buttons: BTreeMap::new(),
        axes: BTreeMap::new(),
    };
    save_session(&session)?;
    println!("Controle: {} (VID:PID {:04x}:{:04x}, SDL GUID {})",
        pad.name, pad.vendor_id, pad.product_id, pad.device_info().guid);
    println!("Dispositivo: {} | {} botoes, {} eixos",
        pad.path.display(), pad.keys.len(), pad.axes.len());
    println!("Sessao iniciada. Primeiro passo:");
    if let Some(step) = next_step(&session) {
        print_step(&step, 1, steps().len());
    }
    Ok(())
}

pub fn capture(field: &str, device_hint: Option<&str>) -> Result<()> {
    let mut session = load_session()?;
    let all = steps();
    let expected = next_step(&session).ok_or_else(|| anyhow!("calibracao ja concluida, rode 'rustps2 pad finish'"))?;
    if field != expected.field {
        bail!("proximo campo esperado eh '{}', nao '{}'", expected.field, field);
    }
    let index = all.iter().position(|s| s.field == field).unwrap() + 1;
    print_step(&expected, index, all.len());

    let (pad, mut dev) = evdev::open(device_hint.or(Some(&session.device.event_path)))?;
    let threshold = 0.5f32;
    let used: Vec<Binding> = session
        .buttons
        .values()
        .chain(session.axes.values())
        .filter_map(|s| Binding::decode(s).ok())
        .collect();

    let binding = loop {
        match evdev::next_input(&mut dev, &pad, threshold)? {
            Some(input) if input.pressed => {
                if expected.require_axis && !matches!(input.binding, Binding::Axis(..)) {
                    println!("  -> precisa ser um eixo analogico, nao botao; tente novamente");
                    continue;
                }
                if used.contains(&input.binding) {
                    println!("  -> essa entrada ja foi usada em outro campo; tente outra");
                    continue;
                }
                break input.binding;
            }
            _ => continue,
        }
    };

    // Aguarda soltar para nao capturar o mesmo sinal no passo seguinte.
    loop {
        match evdev::next_input(&mut dev, &pad, threshold)? {
            Some(input) if !input.pressed => break,
            _ => continue,
        }
    }

    let encoded = binding.encode();
    if PS2_BUTTONS.contains(&field) {
        session.buttons.insert(field.to_string(), encoded.clone());
    } else if PS2_AXES.contains(&field) {
        session.axes.insert(field.to_string(), encoded.clone());
    }
    save_session(&session)?;
    println!("  -> {field} = {encoded}");

    if let Some(next) = next_step(&session) {
        let next_index = all.iter().position(|s| s.field == next.field).unwrap() + 1;
        println!("Proximo passo:");
        print_step(&next, next_index, all.len());
    } else {
        println!("Todos os campos mapeados! Rode 'rustps2 pad finish' para salvar.");
    }
    Ok(())
}

pub fn finish(out_path: Option<&str>) -> Result<()> {
    let session = load_session()?;
    let map = ControlMap {
        device: session.device,
        settings: ControlSettings::default(),
        buttons: session.buttons,
        axes: session.axes,
    };
    check_missing(&map)?;
    let path = out_path.unwrap_or(CONTROL_MAP_PATH);
    map.save(path)?;
    fs::remove_file(SESSION_PATH)?;
    println!("Mapa salvo em {path}");
    println!("GUID SDL para gamecontrollerdb.txt: {}", map.device.guid);
    Ok(())
}

pub fn calibrate(device_hint: Option<&str>, out_path: Option<&str>) -> Result<()> {
    start(device_hint)?;
    for step in steps() {
        capture(step.field, device_hint)?;
    }
    finish(out_path)
}

pub fn print_layout() {
    println!("Campos do mapa PS2 (ordem da calibracao):");
    for (i, step) in steps().iter().enumerate() {
        println!("  {:2}. [{:20}] {} -> {}", i + 1, step.part, step.field, step.prompt);
    }
}

pub fn check_missing(map: &ControlMap) -> Result<()> {
    let mut missing = Vec::new();
    for &name in PS2_BUTTONS {
        if map.button(name).is_none() {
            missing.push(name);
        }
    }
    for &name in PS2_AXES {
        if map.axis(name).is_none() {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        bail!("mapa incompleto, faltam: {}", missing.join(", "));
    }
    Ok(())
}
