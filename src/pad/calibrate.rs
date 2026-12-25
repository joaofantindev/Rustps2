//! Assistente interativo de mapeamento do controle PS2, salvo em TOML.

use super::evdev;
use crate::config::{Binding, ControlMap, ControlSettings, PS2_AXES, PS2_BUTTONS, CONTROL_MAP_PATH};
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::io::{self, Write};

struct Step {
    part: &'static str,
    field: &'static str,
    prompt: &'static str,
    require_axis: bool,
}

fn steps() -> Vec<Step> {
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

pub fn calibrate(device_hint: Option<&str>, out_path: Option<&str>) -> Result<()> {
    let (pad, mut dev) = evdev::open(device_hint)?;
    println!("Controle selecionado: {} (VID:PID {:04x}:{:04x}, SDL GUID {})",
        pad.name, pad.vendor_id, pad.product_id, pad.device_info().guid);
    println!("Dispositivo: {}", pad.path.display());
    println!("Botoes detectados: {} | Eixos detectados: {}", pad.keys.len(), pad.axes.len());
    println!();
    println!("Vou pedir cada controle por partes. Aperte/mova ONLY o item pedido.");
    println!("Pressione Ctrl+C para cancelar (nada e salvo antes do fim).");
    println!();

    let mut buttons: BTreeMap<String, String> = BTreeMap::new();
    let mut axes: BTreeMap<String, String> = BTreeMap::new();
    let mut used: Vec<Binding> = Vec::new();
    let threshold = 0.5f32;
    let steps = steps();

    for (i, step) in steps.iter().enumerate() {
        print!("[{}/{}] {} -> {}: ", i + 1, steps.len(), step.part, step.prompt);
        io::stdout().flush()?;

        loop {
            match evdev::next_input(&mut dev, &pad, threshold)? {
                Some(input) if input.pressed => {
                    if step.require_axis && !matches!(input.binding, Binding::Axis(..)) {
                        println!("(preciso de um eixo analogico, nao botao)");
                        print!("\r[{}/{}] {} -> {}: ", i + 1, steps.len(), step.part, step.prompt);
                        io::stdout().flush()?;
                        continue;
                    }
                    if used.contains(&input.binding) {
                        println!("(essa entrada ja foi usada, escolha outra)");
                        print!("\r[{}/{}] {} -> {}: ", i + 1, steps.len(), step.part, step.prompt);
                        io::stdout().flush()?;
                        continue;
                    }
                    used.push(input.binding);
                    let encoded = input.binding.encode();
                    if PS2_BUTTONS.contains(&step.field) {
                        buttons.insert(step.field.to_string(), encoded.clone());
                    } else if PS2_AXES.contains(&step.field) {
                        axes.insert(step.field.to_string(), encoded.clone());
                    }
                    println!("OK  {}", encoded);
                    break;
                }
                _ => continue,
            }
        }

        // Espera o soltar para nao capturar o mesmo sinal no passo seguinte.
        loop {
            match evdev::next_input(&mut dev, &pad, threshold)? {
                Some(input) if !input.pressed => break,
                _ => continue,
            }
        }
    }

    let map = ControlMap {
        device: pad.device_info(),
        settings: ControlSettings::default(),
        buttons,
        axes,
    };
    let path = out_path.unwrap_or(CONTROL_MAP_PATH);
    map.save(path)?;
    println!();
    println!("Mapa salvo em {path}");
    println!("GUID SDL para gamecontrollerdb.txt: {}", map.device.guid);
    Ok(())
}

pub fn print_layout() {
    println!("Campos do mapa PS2:");
    println!("  Botoes: {}", PS2_BUTTONS.join(", "));
    println!("  Eixos:  {}", PS2_AXES.join(", "));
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
