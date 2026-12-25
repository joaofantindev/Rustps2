//! Assistente interativo de mapeamento do controle PS2, salvo em TOML.
//!
//! Formas de uso:
//! - `pad block left-analog`: captura um bloco inteiro em sequencia, avisando antes de cada item
//! - `pad start` / `pad capture <campo>` / `pad finish`: um passo por chamada
//! - `pad calibrate`: roda todos os passos seguidos no proprio terminal
//!
//! Todo o output e gravado tambem em config/calibration.log.

use super::evdev;
use crate::config::{
    Binding, ControlMap, ControlSettings, DeviceInfo, CONTROL_MAP_PATH,
    PS2_AXES, PS2_BUTTONS,
};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

pub const SESSION_PATH: &str = "config/calibration-session.toml";
pub const LOG_PATH: &str = "config/calibration.log";

/// Imprime na tela e grava no log de calibracao.
macro_rules! outln {
    ($($arg:tt)*) => {{
        let line = format!($($arg)*);
        println!("{line}");
        crate::pad::calibrate::append_log(&line);
    }};
}

pub fn append_log(line: &str) {
    if let Some(parent) = Path::new(LOG_PATH).parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(LOG_PATH) {
        let _ = writeln!(f, "{line}");
    }
}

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
    if let Some(parent) = Path::new(SESSION_PATH).parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(SESSION_PATH, toml::to_string_pretty(session)?)?;
    Ok(())
}

fn step_for(field: &str) -> Option<Step> {
    steps().into_iter().find(|s| s.field == field)
}

fn next_step(session: &CalibrationSession) -> Option<Step> {
    steps().into_iter().find(|s| {
        !session.buttons.contains_key(s.field) && !session.axes.contains_key(s.field)
    })
}

fn is_assigned(session: &CalibrationSession, field: &str) -> bool {
    session.buttons.contains_key(field) || session.axes.contains_key(field)
}

fn print_step(step: &Step, index: usize, total: usize) {
    outln!("[{index}/{total}] {} -> {}", step.part, step.prompt);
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
    outln!("=== Inicio da calibracao ===");
    outln!("Controle: {} (VID:PID {:04x}:{:04x}, SDL GUID {})",
        pad.name, pad.vendor_id, pad.product_id, pad.device_info().guid);
    outln!("Dispositivo: {} | {} botoes, {} eixos",
        pad.path.display(), pad.keys.len(), pad.axes.len());
    if let Some(step) = next_step(&session) {
        outln!("Primeiro passo sugerido:");
        print_step(&step, 1, steps().len());
    }
    Ok(())
}

fn matches_release(captured: Binding, input: &evdev::RawInput) -> bool {
    if input.pressed {
        return false;
    }
    match (captured, input.binding) {
        (Binding::Key(a), Binding::Key(b)) => a == b,
        (Binding::Axis(a, _), Binding::Axis(b, dir)) => a == b && dir == 0,
        _ => false,
    }
}

/// Captura um campo especifico, sem exigir ordem (para calibrar por blocos).
fn capture_one(field: &str, device_hint: Option<&str>, prompt: Option<&str>) -> Result<String> {
    let mut session = load_session()?;
    let step = step_for(field).ok_or_else(|| anyhow!("campo desconhecido: '{field}'"))?;
    if is_assigned(&session, field) {
        bail!("campo '{field}' ja foi mapeado");
    }
    if let Some(p) = prompt {
        outln!("-> {}", p);
    } else {
        outln!("-> {} ({})", step.prompt, step.part);
    }
    io::stdout().flush().ok();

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
                if step.require_axis && !matches!(input.binding, Binding::Axis(..)) {
                    outln!("   (precisa ser um eixo analogico, nao botao; tente novamente)");
                    continue;
                }
                if used.contains(&input.binding) {
                    outln!("   (essa entrada ja foi usada em outro campo; tente outra)");
                    continue;
                }
                break input.binding;
            }
            _ => continue,
        }
    };

    // Aguarda soltar/centralizar a mesma entrada para nao capturar o sinal no passo seguinte.
    loop {
        match evdev::next_input(&mut dev, &pad, threshold)? {
            Some(input) if matches_release(binding, &input) => break,
            _ => continue,
        }
    }

    let encoded = binding.encode();
    if PS2_BUTTONS.contains(&field) {
        session.buttons.insert(field.to_string(), encoded.clone());
    } else {
        session.axes.insert(field.to_string(), encoded.clone());
    }
    save_session(&session)?;
    outln!("   OK: {field} = {encoded}");
    Ok(encoded)
}

pub fn capture(field: &str, device_hint: Option<&str>) -> Result<()> {
    let _ = capture_one(field, device_hint, None)?;
    let session = load_session()?;
    if let Some(next) = next_step(&session) {
        let index = steps().iter().position(|s| s.field == next.field).unwrap() + 1;
        outln!("Proximo passo sugerido:");
        print_step(&next, index, steps().len());
    } else {
        outln!("Todos os campos mapeados! Rode 'rustps2 pad finish' para salvar.");
    }
    Ok(())
}

/// Blocos de calibracao na ordem em que o usuario vai executar os movimentos.
pub fn block(name: &str, device_hint: Option<&str>) -> Result<()> {
    let sequence: &[(&str, &str)] = match name {
        "left-analog" => &[
            ("LUp", "Analogico esquerdo para CIMA"),
            ("LDown", "Analogico esquerdo para BAIXO"),
            ("LRight", "Analogico esquerdo para DIREITA"),
            ("LLeft", "Analogico esquerdo para ESQUERDA"),
            ("L3", "Clique no analogico esquerdo (L3)"),
        ],
        "right-analog" => &[
            ("RUp", "Analogico direito para CIMA"),
            ("RDown", "Analogico direito para BAIXO"),
            ("RRight", "Analogico direito para DIREITA"),
            ("RLeft", "Analogico direito para ESQUERDA"),
            ("R3", "Clique no analogico direito (R3)"),
        ],
        "dpad" => &[
            ("Up", "D-Pad Cima"),
            ("Right", "D-Pad Direita"),
            ("Down", "D-Pad Baixo"),
            ("Left", "D-Pad Esquerda"),
        ],
        "face" => &[
            ("Triangle", "Triangulo"),
            ("Circle", "Circulo"),
            ("Cross", "X (Cross)"),
            ("Square", "Quadrado"),
        ],
        "system" => &[
            ("Select", "Select"),
            ("Start", "Start"),
            ("L1", "L1"),
            ("R1", "R1"),
            ("L2", "L2"),
            ("R2", "R2"),
        ],
        other => bail!("bloco desconhecido '{other}' (use: left-analog, right-analog, dpad, face, system)"),
    };

    // Garante que ha uma sessao ativa, sem sobrescrever o que ja foi mapeado.
    if !Path::new(SESSION_PATH).exists() {
        start(device_hint)?;
    }
    outln!("=== Bloco: {name} ({} passos) ===", sequence.len());
    outln!("Execute na ordem abaixo, aguardando o OK de cada item:");
    for (field, prompt) in sequence {
        capture_one(field, device_hint, Some(prompt))?;
    }
    let session = load_session()?;
    outln!("Bloco '{name}' concluido ({} de 24 campos mapeados).",
        session.buttons.len() + session.axes.len());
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
    outln!("Mapa salvo em {path}");
    outln!("GUID SDL para gamecontrollerdb.txt: {}", map.device.guid);
    outln!("=== Calibracao finalizada ===");
    Ok(())
}

pub fn calibrate(device_hint: Option<&str>, out_path: Option<&str>) -> Result<()> {
    start(device_hint)?;
    for step in steps() {
        capture_one(step.field, device_hint, None)?;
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
