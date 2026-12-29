//! Post-process Sculta's UV-unwrapped, self-contained GLB 2.0 exports.
//! Keep the original binary prefix, scene hierarchy, accessors and UVs intact.
use crate::{graph::Alpha, render::Maps};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};

type Result<T> = std::result::Result<T, String>;
const MAX_INPUT_MIB: u64 = 256;
const MAX_INPUT: u64 = MAX_INPUT_MIB * 1024 * 1024;

pub struct Model {
    doc: Value,
    bin: Vec<u8>,
}

fn u32le(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
}
fn chunk<'a>(input: &mut &'a [u8], kind: &[u8; 4]) -> Result<&'a [u8]> {
    if input.len() < 8 || &input[4..8] != kind {
        return Err("expected GLB JSON and BIN chunks".into());
    }
    let n = u32le(input);
    if !n.is_multiple_of(4) || n > input.len() - 8 {
        return Err("invalid GLB chunk length".into());
    }
    let (body, next) = input[8..].split_at(n);
    *input = next;
    Ok(body)
}
fn array<'a>(doc: &'a mut Value, key: &str) -> Result<&'a mut Vec<Value>> {
    if doc.get(key).is_none() {
        doc[key] = json!([])
    }
    doc[key]
        .as_array_mut()
        .ok_or_else(|| format!("expected GLB {key} array"))
}
fn pad(data: &mut Vec<u8>, byte: u8) {
    data.resize(data.len().next_multiple_of(4), byte);
}

impl Model {
    pub fn open(path: &Path, slot: Option<&str>) -> Result<Self> {
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("glb"))
            || !path.is_file()
        {
            return Err(format!(
                "expected an existing .glb file: {}",
                path.display()
            ));
        }
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|f| f.take(MAX_INPUT + 1).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_INPUT {
            return Err(format!("GLB input exceeds {MAX_INPUT_MIB} MiB"));
        }
        Self::parse(&bytes, slot)
    }
    fn parse(bytes: &[u8], slot: Option<&str>) -> Result<Self> {
        if bytes.len() < 12
            || &bytes[..4] != b"glTF"
            || u32le(&bytes[4..]) != 2
            || u32le(&bytes[8..]) != bytes.len()
        {
            return Err("expected a GLB 2.0 file with a valid length".into());
        }
        let mut cursor = &bytes[12..];
        let mut doc: Value = serde_json::from_slice(chunk(&mut cursor, b"JSON")?)
            .map_err(|e| format!("invalid GLB JSON: {e}"))?;
        let bin = chunk(&mut cursor, b"BIN\0")?;
        if !cursor.is_empty()
            || doc["asset"]["version"] != "2.0"
            || doc["buffers"].as_array().map(Vec::len) != Some(1)
            || doc["buffers"][0].get("uri").is_some()
        {
            return Err("use a self-contained glTF 2.0 GLB with one embedded buffer".into());
        }
        let len = doc["buffers"][0]["byteLength"]
            .as_u64()
            .ok_or("missing GLB buffer byteLength")?;
        if len > bin.len() as u64 || bin.len() as u64 - len > 3 {
            return Err("GLB buffer length mismatch".into());
        }
        if array(&mut doc, "images")?
            .iter()
            .any(|img| img.get("uri").is_some())
        {
            return Err("embedded GLB images only; external image URIs are unsupported".into());
        }
        for name in ["bufferViews", "textures", "materials"] {
            array(&mut doc, name)?;
        }
        let mut model = Self {
            doc,
            bin: bin.to_vec(),
        };
        model.assign(slot)?;
        Ok(model)
    }

    fn assign(&mut self, slot: Option<&str>) -> Result<()> {
        let materials = self.doc["materials"].as_array().unwrap();
        let new_index = materials.len();
        let mut selected = Vec::new();
        let meshes = self.doc["meshes"].as_array().ok_or("GLB has no meshes")?;
        for (m, mesh) in meshes.iter().enumerate() {
            let primitives = mesh["primitives"]
                .as_array()
                .ok_or("GLB mesh has no primitives")?;
            for (p, primitive) in primitives.iter().enumerate() {
                if let Some(name) = slot {
                    let old = primitive["material"]
                        .as_u64()
                        .and_then(|i| materials.get(i as usize));
                    if old.and_then(|v| v["name"].as_str()) != Some(name) {
                        continue;
                    }
                }
                let accessor = |key: &str| {
                    primitive["attributes"][key]
                        .as_u64()
                        .and_then(|i| self.doc["accessors"].get(i as usize))
                };
                let pos = accessor("POSITION").ok_or("GLB primitive lacks POSITION")?;
                let uv = accessor("TEXCOORD_0")
                    .ok_or("missing TEXCOORD_0: apply | unwrap() before exporting from Sculta")?;
                if uv["type"] != "VEC2"
                    || uv["count"] != pos["count"]
                    || uv["count"].as_u64().unwrap_or(0) == 0
                {
                    return Err("TEXCOORD_0 must be a VEC2 per vertex".into());
                }
                selected.push((m, p));
            }
        }
        if selected.is_empty() {
            return Err(format!(
                "no GLB primitives matched {}",
                slot.unwrap_or("the selection")
            ));
        }
        for (m, p) in selected {
            self.doc["meshes"][m]["primitives"][p]["material"] = json!(new_index)
        }
        Ok(())
    }

    fn embed(&mut self, bytes: &[u8]) -> Result<usize> {
        pad(&mut self.bin, 0);
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        let views = array(&mut self.doc, "bufferViews")?;
        let view = views.len();
        views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":bytes.len()}));
        let images = array(&mut self.doc, "images")?;
        let image = images.len();
        images.push(json!({"bufferView":view,"mimeType":"image/png"}));
        let textures = array(&mut self.doc, "textures")?;
        let index = textures.len();
        textures.push(json!({"source":image}));
        Ok(index)
    }

    pub fn save(mut self, out: &Path, maps: &Maps) -> Result<()> {
        // Shortest decimal form, so 0.3 does not turn into 0.30000001192092896.
        let number = |x: f32| json!(x.to_string().parse::<f64>().unwrap());
        let mut texture =
            |file: &str| self.embed(&fs::read(out.join(file)).map_err(|e| e.to_string())?);
        let base = texture("albedo.png")?;
        let normal = texture("normal.png")?;
        let orm = texture("orm.png")?;
        let mut material = json!({
            "name":"Textura",
            "pbrMetallicRoughness":{"baseColorTexture":{"index":base},"metallicRoughnessTexture":{"index":orm}},
            "normalTexture":{"index":normal},"occlusionTexture":{"index":orm}
        });
        if let Some(strength) = maps.emission_strength {
            material["emissiveTexture"] = json!({"index":texture("emission.png")?});
            material["emissiveFactor"] = json!([1, 1, 1]);
            if strength != 1.0 {
                const NAME: &str = "KHR_materials_emissive_strength";
                material["extensions"][NAME]["emissiveStrength"] = number(strength);
                let used = array(&mut self.doc, "extensionsUsed")?;
                if !used.iter().any(|name| name == NAME) {
                    used.push(json!(NAME));
                }
            }
        }
        match maps.alpha {
            None => {}
            Some(Alpha::Blend) => material["alphaMode"] = json!("BLEND"),
            // Holes also show the far side, so a cutout sheet is drawn from both sides.
            Some(Alpha::Cutout(cut)) => {
                material["alphaMode"] = json!("MASK");
                material["alphaCutoff"] = number(cut);
                material["doubleSided"] = json!(true);
            }
        }
        array(&mut self.doc, "materials")?.push(material);
        self.doc["buffers"][0]["byteLength"] = json!(self.bin.len());
        let mut header = serde_json::to_vec(&self.doc).map_err(|e| e.to_string())?;
        pad(&mut header, b' ');
        pad(&mut self.bin, 0);
        let length =
            u32::try_from(28 + header.len() + self.bin.len()).map_err(|_| "GLB exceeds 4 GiB")?;
        let write = || -> std::io::Result<()> {
            let mut file = File::create_new(out.join("textured.glb"))?;
            file.write_all(b"glTF\x02\0\0\0")?;
            file.write_all(&length.to_le_bytes())?;
            for (tag, bytes) in [(b"JSON", header), (b"BIN\0", self.bin)] {
                file.write_all(&(bytes.len() as u32).to_le_bytes())?;
                file.write_all(tag)?;
                file.write_all(&bytes)?;
            }
            file.flush()
        };
        write().map_err(|e| e.to_string())
    }
}
