//! Configuracao TOML do emulador e do mapa de controle.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub const CONFIG_PATH: &str = "config.toml";
pub const CONTROL_MAP_PATH: &str = "config/controlmap.toml";

/// Ordem canonica dos botoes do DualShock 2 (mesma nomenclatura do [Pad1] do PCSX2).
pub const PS2_BUTTONS: &[&str] = &[
    "Up", "Right", "Down", "Left", "Triangle", "Circle", "Cross", "Square",
    "Select", "Start", "L1", "L2", "R1", "R2", "L3", "R3",
];

/// Direcoes dos analogicos, na mesma nomenclatura do [Pad1] do PCSX2.
pub const PS2_AXES: &[&str] = &[
    "LUp", "LRight", "LDown", "LLeft", "RUp", "RRight", "RDown", "RLeft",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub emulator: EmulatorConfig,
    pub graphics: GraphicsConfig,
    pub controller: ControllerConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmulatorConfig {
    pub bios: String,
    pub iso_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphicsConfig {
    pub renderer: String,
    pub internal_resolution: u32,
    pub aspect_ratio: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControllerConfig {
    pub controlmap: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            emulator: EmulatorConfig {
                bios: "bios/scph70004.bin".into(),
                iso_dir: "iso".into(),
            },
            graphics: GraphicsConfig {
                renderer: "vulkan".into(),
                internal_resolution: 2,
                aspect_ratio: "16:9".into(),
            },
            controller: ControllerConfig {
                controlmap: CONTROL_MAP_PATH.into(),
            },
        }
    }
}

pub fn load() -> Result<Config> {
    if !Path::new(CONFIG_PATH).exists() {
        let cfg = Config::default();
        save_config(&cfg)?;
        return Ok(cfg);
    }
    let text = fs::read_to_string(CONFIG_PATH)?;
    toml::from_str(&text).context("erro ao ler config.toml")
}

pub fn save_config(cfg: &Config) -> Result<()> {
    fs::write(CONFIG_PATH, toml::to_string_pretty(cfg)?)?;
    Ok(())
}

/// Um bind de entrada: botao (key) ou eixo/hat com direcao (+/-).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binding {
    Key(u16),
    Axis(u16, i8),
}

impl Binding {
    pub fn encode(self) -> String {
        match self {
            Binding::Key(code) => format!("key:0x{code:04x}"),
            Binding::Axis(code, dir) => format!("axis:0x{code:04x}:{}", if dir < 0 { '-' } else { '+' }),
        }
    }

    pub fn decode(text: &str) -> Result<Self> {
        let parts: Vec<&str> = text.split(':').collect();
        match parts.as_slice() {
            ["key", hex] => Ok(Binding::Key(u16::from_str_radix(hex.trim_start_matches("0x"), 16)?)),
            ["axis", hex, dir] => {
                let code = u16::from_str_radix(hex.trim_start_matches("0x"), 16)?;
                let dir = match *dir {
                    "-" => -1,
                    "+" => 1,
                    _ => bail!("direcao invalida em '{text}' (use + ou -)"),
                };
                Ok(Binding::Axis(code, dir))
            }
            _ => bail!("bind invalido: '{text}' (use key:0x.... ou axis:0x....:+/-)"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub guid: String,
    #[serde(default)]
    pub event_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlSettings {
    pub axis_threshold: f32,
    pub deadzone: f32,
    pub axis_scale: f32,
}

impl Default for ControlSettings {
    fn default() -> Self {
        Self {
            axis_threshold: 0.5,
            deadzone: 0.0,
            axis_scale: 1.33,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlMap {
    pub device: DeviceInfo,
    #[serde(default)]
    pub settings: ControlSettings,
    pub buttons: BTreeMap<String, String>,
    pub axes: BTreeMap<String, String>,
}

impl ControlMap {
    pub fn button(&self, name: &str) -> Option<Binding> {
        self.buttons.get(name).and_then(|s| Binding::decode(s).ok())
    }

    pub fn axis(&self, name: &str) -> Option<Binding> {
        self.axes.get(name).and_then(|s| Binding::decode(s).ok())
    }

    pub fn save(&self, path: &str) -> Result<()> {
        if let Some(parent) = Path::new(path).parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn load(path: &str) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("mapa de controle nao encontrado em {path} (rode 'rustps2 pad calibrate')"))?;
        toml::from_str(&text).context("erro ao ler controlmap.toml")
    }
}

/// GUID SDL3/SDL2 no formato usado pelo gamecontrollerdb.txt do NFSC.
pub fn sdl_guid(vendor_id: u16, product_id: u16) -> String {
    let v = vendor_id.to_le_bytes();
    let p = product_id.to_le_bytes();
    format!("03000000{:02x}{:02x}0000{:02x}{:02x}000000000000", v[0], v[1], p[0], p[1])
}
