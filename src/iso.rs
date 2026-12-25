//! Leitura minima de ISO9660 (PS2) direto de .iso ou de um .zip sem extrair.

use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

const SECTOR_SIZE: usize = 2048;

#[derive(Debug, Clone)]
pub struct IsoInfo {
    pub source: String,
    pub volume_id: String,
    pub sectors: u32,
    pub serial: Option<String>,
    pub boot: Option<String>,
}

impl std::fmt::Display for IsoInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "Fonte:       {}", self.source)?;
        writeln!(f, "Volume:      {}", self.volume_id)?;
        writeln!(f, "Tamanho:     {} MiB", self.sectors as u64 * SECTOR_SIZE as u64 / (1024 * 1024))?;
        writeln!(f, "Serial:      {}", self.serial.as_deref().unwrap_or("(desconhecido)"))?;
        write!(f, "BOOT2:       {}", self.boot.as_deref().unwrap_or("(ausente)"))
    }
}

/// Leitor sequencial de setores com cache (funciona tanto em File quanto em ZipFile,
/// que nao implementa Seek quando o entrada esta comprimida).
struct SectorReader<R: Read> {
    inner: R,
    pos_lba: u32,
    cache: HashMap<u32, Vec<u8>>,
}

impl<R: Read> SectorReader<R> {
    fn new(inner: R) -> Self {
        Self { inner, pos_lba: 0, cache: HashMap::new() }
    }

    fn sector(&mut self, lba: u32) -> Result<&[u8]> {
        if self.cache.contains_key(&lba) {
            return Ok(&self.cache[&lba]);
        }
        while self.pos_lba < lba {
            let mut skip = [0u8; SECTOR_SIZE];
            self.inner.read_exact(&mut skip).context("erro ao avancar na ISO")?;
            self.pos_lba += 1;
        }
        let mut buf = vec![0u8; SECTOR_SIZE];
        self.inner.read_exact(&mut buf).context("setor incompleto na ISO")?;
        self.pos_lba += 1;
        self.cache.insert(lba, buf);
        Ok(&self.cache[&lba])
    }

    fn extent(&mut self, lba: u32, size: u32) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(size as usize);
        let sectors = size.div_ceil(SECTOR_SIZE as u32);
        for s in 0..sectors {
            let sector = self.sector(lba + s)?;
            let take = ((size as usize) - out.len()).min(SECTOR_SIZE);
            out.extend_from_slice(&sector[..take]);
        }
        Ok(out)
    }
}

fn u32le(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// Procura um arquivo no diretorio raiz da ISO9660.
fn find_root_file<R: Read>(
    reader: &mut SectorReader<R>,
    root_lba: u32,
    root_size: u32,
    wanted: &str,
) -> Result<Option<(u32, u32)>> {
    let sectors = root_size.div_ceil(SECTOR_SIZE as u32);
    for s in 0..sectors {
        let sector = reader.sector(root_lba + s)?;
        let mut offset = 0usize;
        loop {
            if offset >= SECTOR_SIZE {
                break;
            }
            let len = sector[offset] as usize;
            if len == 0 || len < 33 || offset + len > SECTOR_SIZE {
                break;
            }
            let rec = &sector[offset..offset + len];
            let extent = u32le(&rec[2..6]);
            let size = u32le(&rec[10..14]);
            let name_len = rec[32] as usize;
            if 33 + name_len <= len {
                let name = String::from_utf8_lossy(&rec[33..33 + name_len]);
                let clean = name.split(';').next().unwrap_or(&name);
                if clean.eq_ignore_ascii_case(wanted) {
                    return Ok(Some((extent, size)));
                }
            }
            offset += len;
        }
    }
    Ok(None)
}

fn inspect_reader<R: Read>(inner: R, source: &str) -> Result<IsoInfo> {
    let mut reader = SectorReader::new(inner);
    let mut volume_id = String::new();
    let mut sectors = 0u32;
    let mut root = None;

    for lba in 16..80 {
        let data = reader.sector(lba)?;
        if &data[1..6] != b"CD001" {
            bail!("nao eh uma ISO9660 valida (descritor de volume ausente)");
        }
        match data[0] {
            1 => {
                volume_id = String::from_utf8_lossy(&data[8..40]).trim().to_string();
                sectors = u32le(&data[80..84]);
                let rec = &data[156..190];
                root = Some((u32le(&rec[2..6]), u32le(&rec[10..14])));
                break;
            }
            255 => break,
            _ => continue,
        }
    }

    let (root_lba, root_size) = root.ok_or_else(|| anyhow!("descritor primario de volume ausente"))?;
    let mut info = IsoInfo {
        source: source.to_string(),
        volume_id,
        sectors,
        serial: None,
        boot: None,
    };

    if let Some((lba, size)) = find_root_file(&mut reader, root_lba, root_size, "SYSTEM.CNF")? {
        let cnf = reader.extent(lba, size)?;
        let text = String::from_utf8_lossy(&cnf);
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim().eq_ignore_ascii_case("BOOT2") {
                    let boot = value.trim().trim_matches('"');
                    let file = boot.rsplit(['\\', '/']).next().unwrap_or(boot);
                    let serial = file.split(';').next().unwrap_or(file).trim();
                    info.boot = Some(boot.to_string());
                    info.serial = Some(serial.to_string());
                }
            }
        }
    }

    Ok(info)
}

/// Aceita um .iso direto ou um .zip que contenha um .iso (streaming, sem extrair).
pub fn inspect(path: &str) -> Result<IsoInfo> {
    let p = Path::new(path);
    if !p.exists() {
        bail!("arquivo nao encontrado: {path}");
    }
    if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        let file = File::open(p)?;
        let mut archive = ZipArchive::new(file).context("erro ao abrir zip")?;
        let index = (0..archive.len()).find(|&i| {
            archive
                .by_index(i)
                .ok()
                .and_then(|f| f.name().ok().map(|n| n.to_lowercase().ends_with(".iso")))
                .unwrap_or(false)
        });
        let index = index.ok_or_else(|| anyhow!("nenhum .iso encontrado dentro do zip"))?;
        let mut entry = archive.by_index(index)?;
        let name = entry.name()?.to_string();
        inspect_reader(&mut entry, &format!("{path} :: {name}"))
    } else {
        let file = File::open(p)?;
        inspect_reader(file, path)
    }
}
