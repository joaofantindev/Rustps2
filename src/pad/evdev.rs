//! Leitura de dispositivos de entrada via evdev (/dev/input/event*).

use crate::config::{Binding, sdl_guid, DeviceInfo};
use anyhow::{anyhow, bail, Result};
use evdev::{Device, EventType};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const BTN_JOYSTICK: u16 = 0x120;
const BTN_GAMEPAD: u16 = 0x130;

#[derive(Debug, Clone)]
pub struct RawInput {
    pub binding: Binding,
    pub pressed: bool,
    pub normalized: f32,
}

#[derive(Debug, Clone)]
pub struct PadDevice {
    pub path: PathBuf,
    pub name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub keys: Vec<u16>,
    pub axes: Vec<u16>,
    pub axis_limits: HashMap<u16, (i32, i32)>,
}

impl PadDevice {
    fn from_dev(path: &Path, dev: &Device) -> Self {
        let keys: Vec<u16> = dev
            .supported_keys()
            .map(|set| set.iter().map(|k| k.0).collect())
            .unwrap_or_default();
        let axes: Vec<u16> = dev
            .supported_absolute_axes()
            .map(|set| set.iter().map(|a| a.0).collect())
            .unwrap_or_default();

        let mut axis_limits = HashMap::new();
        if let Ok(infos) = dev.get_absinfo() {
            for (axis, info) in infos {
                axis_limits.insert(axis.0, (info.minimum(), info.maximum()));
            }
        }

        let id = dev.input_id();
        Self {
            path: path.to_path_buf(),
            name: dev.name().unwrap_or("(sem nome)").trim().to_string(),
            vendor_id: id.vendor(),
            product_id: id.product(),
            keys,
            axes,
            axis_limits,
        }
    }

    pub fn is_pad(&self) -> bool {
        self.keys.iter().any(|&k| k == BTN_GAMEPAD || k == BTN_JOYSTICK)
    }

    pub fn device_info(&self) -> DeviceInfo {
        DeviceInfo {
            name: self.name.clone(),
            vendor_id: self.vendor_id,
            product_id: self.product_id,
            guid: sdl_guid(self.vendor_id, self.product_id),
            event_path: self.path.display().to_string(),
        }
    }

    pub fn normalize(&self, code: u16, value: i32) -> f32 {
        let (min, max) = self.axis_limits.get(&code).copied().unwrap_or((0, 255));
        let span = (max - min) as f32;
        if span <= 0.0 {
            return 0.0;
        }
        ((value - min) as f32 / span) * 2.0 - 1.0
    }
}

pub fn list_devices() -> Result<Vec<PadDevice>> {
    let mut out = Vec::new();
    for (path, dev) in evdev::enumerate() {
        let pad = PadDevice::from_dev(&path, &dev);
        if pad.is_pad() {
            out.push(pad);
        }
    }
    Ok(out)
}

pub fn open(hint: Option<&str>) -> Result<(PadDevice, Device)> {
    let devices = list_devices()?;
    if devices.is_empty() {
        bail!("nenhum controle/joystick encontrado em /dev/input (conecte o controle PS2 via USB)");
    }

    let chosen = if let Some(hint) = hint {
        devices
            .iter()
            .find(|d| d.path.to_string_lossy().contains(hint) || d.name.to_lowercase().contains(&hint.to_lowercase()))
            .ok_or_else(|| anyhow!("nenhum controle corresponde a '{hint}'"))?
    } else {
        devices
            .iter()
            .find(|d| d.vendor_id == 0x0079 && d.product_id == 0x0006)
            .or_else(|| devices.first())
            .ok_or_else(|| anyhow!("nenhum controle encontrado"))?
    };

    let dev = Device::open(&chosen.path)?;
    Ok((chosen.clone(), dev))
}

/// Converte o proximo evento util (botao ou eixo/hat) em RawInput.
pub fn next_input(dev: &mut Device, pad: &PadDevice, threshold: f32) -> Result<Option<RawInput>> {
    for evt in dev.fetch_events()? {
        match evt.event_type() {
            et if et == EventType::KEY => {
                let pressed = evt.value() != 0;
                return Ok(Some(RawInput {
                    binding: Binding::Key(evt.code()),
                    pressed,
                    normalized: if pressed { 1.0 } else { 0.0 },
                }));
            }
            et if et == EventType::ABSOLUTE => {
                let norm = pad.normalize(evt.code(), evt.value());
                let dir = if norm >= threshold {
                    1
                } else if norm <= -threshold {
                    -1
                } else {
                    // somente a zona neutra gera soltura; evitar ruido do sentido oposto
                    return Ok(Some(RawInput {
                        binding: Binding::Axis(evt.code(), 0),
                        pressed: false,
                        normalized: norm,
                    }));
                };
                return Ok(Some(RawInput {
                    binding: Binding::Axis(evt.code(), dir),
                    pressed: true,
                    normalized: norm,
                }));
            }
            _ => continue,
        }
    }
    Ok(None)
}
