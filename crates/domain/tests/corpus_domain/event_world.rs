use super::support::{
    DispatchError, ExecutedCase, JsonMap, assert_domain_normalized, exact_array, execute_topic,
    input_object, invalid_case, normalize_u64, normalized_error, normalized_ok, optional_array,
    optional_u8, optional_u16, required_array, required_i32, required_string, required_u8,
    required_u16, required_u64, value_array, value_i32, value_object, value_u8, value_u16,
    value_u64,
};
use crate::runtime_corpus::{CorpusConsumer, FrozenCase};
use domain::{
    BIOMES_PER_SECTION, BiomeSection, BlockChange, BlockChanges, BlockChangesParts, BlockPos,
    ChunkPos, ChunkSnapshot, ChunkSnapshotParts, Dimension, DomainError, ForgetChunks,
    ForgetChunksParts, PalettedSection,
};
use serde_json::Value;

pub const EXPECTED_COUNT: usize = 38;

const RULES: &[&str] = &["chunk-snapshot", "block-changes", "forget-chunks"];

pub fn owns(case: &FrozenCase) -> bool {
    if case.consumer != CorpusConsumer::Domain || case.family != "domain.event" {
        return false;
    }
    let rule = match case
        .input_json
        .as_ref()
        .and_then(|v| v.get("rule"))
        .and_then(|v| v.as_str())
    {
        Some(r) => r,
        None => return false,
    };
    RULES.contains(&rule)
}

pub fn execute(case: &FrozenCase) -> Result<serde_json::Value, DispatchError> {
    let input = input_object(case)?;
    let rule = required_string(case, input, "rule")?;
    match rule {
        "chunk-snapshot" => execute_chunk_snapshot(case, input),
        "block-changes" => execute_block_changes(case, input),
        "forget-chunks" => execute_forget_chunks(case, input),
        unknown => Err(invalid_case(
            case,
            format!("unknown world event rule '{unknown}'"),
        )),
    }
}

struct Rejection {
    category: &'static str,
    rule: &'static str,
    error: Option<DomainError>,
}

impl Rejection {
    fn classifier(category: &'static str, rule: &'static str) -> Self {
        Self {
            category,
            rule,
            error: None,
        }
    }
}

const DIMENSION_OVERWORLD: i32 = 0;

const DIMENSION_DEPTHS: i32 = 1;

const SECTIONS_PER_CHUNK: usize = 24;

const STORAGE_SINGLE: u8 = 0;

const STORAGE_INDEXED: u8 = 1;

const STORAGE_DIRECT: u8 = 2;

const BIOME_STORAGE_SINGLE: u8 = 0;

const BIOME_STORAGE_DENSE: u8 = 1;

fn dimension_rejection(dimension: i32, rule: &'static str) -> Option<Rejection> {
    if dimension == DIMENSION_OVERWORLD || dimension == DIMENSION_DEPTHS {
        return None;
    }
    Some(match u8::try_from(dimension) {
        Ok(_) => Rejection {
            category: "invalid-enum",
            rule,
            error: Some(DomainError::InvalidDimension),
        },
        Err(_) => Rejection::classifier("invalid-enum", rule),
    })
}

fn classification_conflict(case: &FrozenCase, subject: &str, rule: &str) -> DispatchError {
    let classified = if rule.is_empty() { "accept" } else { rule };
    invalid_case(
        case,
        format!("{subject} classification '{classified}' disagrees with the Rust constructor"),
    )
}

enum SectionShape {
    Single {
        block: u16,
    },
    Indexed {
        bits: u8,
        palette: Vec<u16>,
        packed: Vec<u64>,
    },
    Direct {
        packed: Vec<u64>,
    },
}

enum BiomeShape {
    Single { biome: u8 },
    Dense { cells: Vec<u8> },
}

struct RawSnapshot {
    dimension: i32,
    chunk: [i32; 2],
    revision: u64,
    sections: Vec<SectionShape>,
    biomes: Vec<BiomeShape>,
}

struct RawChanges {
    dimension: i32,
    chunk: [i32; 2],
    base_revision: u64,
    new_revision: u64,
    changes: Vec<([i32; 3], u16)>,
}

struct RawForget {
    dimension: i32,
    chunks: Vec<[i32; 2]>,
}

fn execute_chunk_snapshot(
    case: &FrozenCase,
    input: &JsonMap,
) -> Result<serde_json::Value, DispatchError> {
    let raw = parse_snapshot(case, input)?;

    match snapshot_rejection(&raw) {
        Some(rejection) => {
            verify_snapshot_rejection(case, &raw, &rejection)?;
            normalized_error(
                case,
                rejection.category,
                rejection.rule,
                snapshot_projection(&raw),
            )
        }
        None => {
            let snapshot = construct_snapshot(case, &raw)?;
            Ok(normalized_ok("chunk-snapshot", snapshot_fields(&snapshot)))
        }
    }
}

fn execute_block_changes(
    case: &FrozenCase,
    input: &JsonMap,
) -> Result<serde_json::Value, DispatchError> {
    let raw = parse_block_changes(case, input)?;

    match block_changes_rejection(&raw) {
        Some(rejection) => {
            verify_block_changes_rejection(case, &raw, &rejection)?;
            normalized_error(
                case,
                rejection.category,
                rejection.rule,
                changes_projection(&raw),
            )
        }
        None => {
            let batch = construct_block_changes(case, &raw)?;
            Ok(normalized_ok("block-changes", changes_fields(&batch)))
        }
    }
}

fn execute_forget_chunks(
    case: &FrozenCase,
    input: &JsonMap,
) -> Result<serde_json::Value, DispatchError> {
    let raw = parse_forget(case, input)?;

    match forget_rejection(&raw) {
        Some(rejection) => {
            verify_forget_rejection(case, &raw, &rejection)?;
            normalized_error(
                case,
                rejection.category,
                rejection.rule,
                forget_projection(&raw),
            )
        }
        None => {
            let forget = construct_forget(case, &raw)?;
            Ok(normalized_ok("forget-chunks", forget_fields(&forget)))
        }
    }
}

fn parse_snapshot(case: &FrozenCase, input: &JsonMap) -> Result<RawSnapshot, DispatchError> {
    let dimension = required_i32(case, input, "dimension")?;
    let chunk = parse_chunk(case, input)?;
    let revision = required_u64(case, input, "revision")?;
    let section_values = required_array(case, input, "sections")?;
    let mut sections = Vec::with_capacity(section_values.len());
    for (index, value) in section_values.iter().enumerate() {
        sections.push(parse_section(case, &format!("sections[{index}]"), value)?);
    }
    let biome_values = required_array(case, input, "biomes")?;
    let mut biomes = Vec::with_capacity(biome_values.len());
    for (index, value) in biome_values.iter().enumerate() {
        biomes.push(parse_biome_section(
            case,
            &format!("biomes[{index}]"),
            value,
        )?);
    }
    Ok(RawSnapshot {
        dimension,
        chunk,
        revision,
        sections,
        biomes,
    })
}

fn parse_biome_section(
    case: &FrozenCase,
    path: &str,
    value: &Value,
) -> Result<BiomeShape, DispatchError> {
    let section = value_object(case, path, value)?;
    let storage = required_u8(case, section, "storage")?;
    match storage {
        BIOME_STORAGE_SINGLE => {
            let biome = optional_u8(case, section, "single")?
                .ok_or_else(|| invalid_case(case, format!("{path} requires a single biome")))?;
            Ok(BiomeShape::Single { biome })
        }
        BIOME_STORAGE_DENSE => {
            let cell_values = optional_array(case, section, "cells")?
                .ok_or_else(|| invalid_case(case, format!("{path} requires biome cells")))?;
            let mut cells = Vec::with_capacity(cell_values.len());
            for (index, entry) in cell_values.iter().enumerate() {
                cells.push(value_u8(case, &format!("{path}.cells[{index}]"), entry)?);
            }
            Ok(BiomeShape::Dense { cells })
        }
        other => Err(invalid_case(
            case,
            format!("{path} names unknown biome storage {other}"),
        )),
    }
}

fn parse_block_changes(case: &FrozenCase, input: &JsonMap) -> Result<RawChanges, DispatchError> {
    let dimension = required_i32(case, input, "dimension")?;
    let chunk = parse_chunk(case, input)?;
    let base_revision = required_u64(case, input, "base_revision")?;
    let new_revision = required_u64(case, input, "new_revision")?;
    let change_values = required_array(case, input, "changes")?;
    let mut changes = Vec::with_capacity(change_values.len());
    for (index, value) in change_values.iter().enumerate() {
        let path = format!("changes[{index}]");
        let change = value_object(case, &path, value)?;
        let position_values = required_array(case, change, "position")?;
        let position_path = format!("{path}.position");
        let slots = exact_array::<3>(case, &position_path, position_values)?;
        let position = [
            value_i32(case, &format!("{position_path}[0]"), &slots[0])?,
            value_i32(case, &format!("{position_path}[1]"), &slots[1])?,
            value_i32(case, &format!("{position_path}[2]"), &slots[2])?,
        ];
        let block = required_u16(case, change, "block")?;
        changes.push((position, block));
    }
    Ok(RawChanges {
        dimension,
        chunk,
        base_revision,
        new_revision,
        changes,
    })
}

fn parse_forget(case: &FrozenCase, input: &JsonMap) -> Result<RawForget, DispatchError> {
    let dimension = required_i32(case, input, "dimension")?;
    let chunk_values = required_array(case, input, "chunks")?;
    let mut chunks = Vec::with_capacity(chunk_values.len());
    for (index, value) in chunk_values.iter().enumerate() {
        let path = format!("chunks[{index}]");
        let coordinates = value_array(case, &path, value)?;
        let slots = exact_array::<2>(case, &path, coordinates)?;
        chunks.push([
            value_i32(case, &format!("{path}[0]"), &slots[0])?,
            value_i32(case, &format!("{path}[1]"), &slots[1])?,
        ]);
    }
    Ok(RawForget { dimension, chunks })
}

fn parse_chunk(case: &FrozenCase, input: &JsonMap) -> Result<[i32; 2], DispatchError> {
    let values = required_array(case, input, "chunk")?;
    let slots = exact_array::<2>(case, "chunk", values)?;
    Ok([
        value_i32(case, "chunk[0]", &slots[0])?,
        value_i32(case, "chunk[1]", &slots[1])?,
    ])
}

fn parse_section(
    case: &FrozenCase,
    path: &str,
    value: &Value,
) -> Result<SectionShape, DispatchError> {
    let section = value_object(case, path, value)?;
    let storage = required_u8(case, section, "storage")?;
    match storage {
        STORAGE_SINGLE => {
            let block = optional_u16(case, section, "single")?
                .ok_or_else(|| invalid_case(case, format!("{path} requires a single block")))?;
            Ok(SectionShape::Single { block })
        }
        STORAGE_INDEXED => {
            let bits = optional_u8(case, section, "bits")?
                .ok_or_else(|| invalid_case(case, format!("{path} requires bits")))?;
            let palette_values = optional_array(case, section, "palette")?
                .ok_or_else(|| invalid_case(case, format!("{path} requires a palette")))?;
            let mut palette = Vec::with_capacity(palette_values.len());
            for (index, entry) in palette_values.iter().enumerate() {
                palette.push(value_u16(case, &format!("{path}.palette[{index}]"), entry)?);
            }
            let packed = parse_words(case, path, section)?;
            Ok(SectionShape::Indexed {
                bits,
                palette,
                packed,
            })
        }
        STORAGE_DIRECT => Ok(SectionShape::Direct {
            packed: parse_words(case, path, section)?,
        }),
        other => Err(invalid_case(
            case,
            format!("{path} names unknown storage {other}"),
        )),
    }
}

fn parse_words(
    case: &FrozenCase,
    path: &str,
    section: &JsonMap,
) -> Result<Vec<u64>, DispatchError> {
    let mut words = Vec::new();
    if let Some(values) = optional_array(case, section, "packed")? {
        for (index, entry) in values.iter().enumerate() {
            words.push(value_u64(case, &format!("{path}.packed[{index}]"), entry)?);
        }
    }
    Ok(words)
}

fn build_section(shape: &SectionShape) -> Result<PalettedSection, DomainError> {
    match shape {
        SectionShape::Single { block } => PalettedSection::single(*block),
        SectionShape::Indexed {
            bits,
            palette,
            packed,
        } => PalettedSection::indexed(
            *bits,
            palette.clone().into_boxed_slice(),
            packed.clone().into_boxed_slice(),
        ),
        SectionShape::Direct { packed } => {
            PalettedSection::direct(packed.clone().into_boxed_slice())
        }
    }
}

fn section_rule(shape: &SectionShape, error: &DomainError) -> Option<(&'static str, &'static str)> {
    match (shape, error) {
        (SectionShape::Single { .. }, DomainError::InvalidBlock) => {
            Some(("invalid-enum", "chunk_snapshot.section_single_registered"))
        }
        (SectionShape::Indexed { .. }, DomainError::InvalidSectionBits) => {
            Some(("invalid-enum", "chunk_snapshot.section_indexed_bits"))
        }
        (SectionShape::Indexed { bits, palette, .. }, DomainError::InvalidSectionPalette) => {
            if palette.is_empty() || palette.len() > 1usize << bits {
                Some(("invalid-value", "chunk_snapshot.section_palette_bounds"))
            } else {
                Some(("invalid-enum", "chunk_snapshot.section_palette_unique"))
            }
        }
        (SectionShape::Indexed { .. }, DomainError::InvalidBlock) => {
            Some(("invalid-enum", "chunk_snapshot.section_palette_registered"))
        }
        (SectionShape::Indexed { .. }, DomainError::InvalidSectionWords) => {
            Some(("invalid-value", "chunk_snapshot.section_words_exact"))
        }
        (SectionShape::Indexed { .. }, DomainError::InvalidSectionSlot) => {
            Some(("invalid-enum", "chunk_snapshot.section_slot_in_palette"))
        }
        (SectionShape::Direct { .. }, DomainError::InvalidSectionWords) => {
            Some(("invalid-value", "chunk_snapshot.section_words_exact"))
        }
        (SectionShape::Direct { .. }, DomainError::InvalidSectionHighBits) => {
            Some(("invalid-value", "chunk_snapshot.section_direct_high_bits"))
        }
        (SectionShape::Direct { .. }, DomainError::InvalidBlock) => Some((
            "invalid-enum",
            "chunk_snapshot.section_direct_block_registered",
        )),
        _ => None,
    }
}

fn section_rejection(shape: &SectionShape) -> Option<Rejection> {
    let error = build_section(shape).err()?;
    let (category, rule) = section_rule(shape, &error)?;
    Some(Rejection {
        category,
        rule,
        error: Some(error),
    })
}

fn build_biome_section(shape: &BiomeShape) -> Result<BiomeSection, DomainError> {
    match shape {
        BiomeShape::Single { biome } => BiomeSection::from_raw_single(*biome),
        BiomeShape::Dense { cells } => {
            let raw: [u8; BIOMES_PER_SECTION] = cells
                .as_slice()
                .try_into()
                .map_err(|_| DomainError::InvalidBiomeSection)?;
            BiomeSection::from_raw_dense(&raw)
        }
    }
}

fn biome_rejection(shape: &BiomeShape) -> Option<Rejection> {
    let error = build_biome_section(shape).err()?;
    let (category, rule) = match (shape, error) {
        (BiomeShape::Single { .. }, DomainError::InvalidBiome) => {
            ("invalid-enum", "chunk_snapshot.biome_single_registered")
        }
        (BiomeShape::Dense { .. }, DomainError::InvalidBiomeSection) => {
            ("invalid-value", "chunk_snapshot.biome_dense_length")
        }
        (BiomeShape::Dense { .. }, DomainError::InvalidBiome) => {
            ("invalid-enum", "chunk_snapshot.biome_dense_registered")
        }
        _ => return None,
    };
    Some(Rejection {
        category,
        rule,
        error: Some(error),
    })
}

fn snapshot_rejection(raw: &RawSnapshot) -> Option<Rejection> {
    if let Some(rejection) = dimension_rejection(raw.dimension, "chunk_snapshot.dimension") {
        return Some(rejection);
    }
    if raw.revision == 0 {
        return Some(Rejection {
            category: "invalid-value",
            rule: "chunk_snapshot.revision_nonzero",
            error: Some(DomainError::InvalidRevision),
        });
    }
    if raw.sections.len() != SECTIONS_PER_CHUNK {
        return Some(Rejection::classifier(
            "invalid-value",
            "chunk_snapshot.section_count",
        ));
    }
    for shape in &raw.sections {
        if let Some(rejection) = section_rejection(shape) {
            return Some(rejection);
        }
    }
    if raw.biomes.len() != SECTIONS_PER_CHUNK {
        return Some(Rejection::classifier(
            "invalid-value",
            "chunk_snapshot.biome_count",
        ));
    }
    for shape in &raw.biomes {
        if let Some(rejection) = biome_rejection(shape) {
            return Some(rejection);
        }
    }
    None
}

fn build_column(
    case: &FrozenCase,
    shapes: &[SectionShape],
) -> Result<Box<[PalettedSection; SECTIONS_PER_CHUNK]>, DispatchError> {
    let mut sections = Vec::with_capacity(shapes.len());
    for (index, shape) in shapes.iter().enumerate() {
        sections.push(build_section(shape).map_err(|_| {
            classification_conflict(case, "chunk-snapshot", &format!("sections[{index}]"))
        })?);
    }
    Box::<[PalettedSection; SECTIONS_PER_CHUNK]>::try_from(sections.into_boxed_slice())
        .map_err(|_| classification_conflict(case, "chunk-snapshot", "section_count"))
}

fn build_biome_column(
    case: &FrozenCase,
    shapes: &[BiomeShape],
) -> Result<Box<[BiomeSection; SECTIONS_PER_CHUNK]>, DispatchError> {
    let mut biomes = Vec::with_capacity(shapes.len());
    for (index, shape) in shapes.iter().enumerate() {
        biomes.push(build_biome_section(shape).map_err(|_| {
            classification_conflict(case, "chunk-snapshot", &format!("biomes[{index}]"))
        })?);
    }
    Box::<[BiomeSection; SECTIONS_PER_CHUNK]>::try_from(biomes.into_boxed_slice())
        .map_err(|_| classification_conflict(case, "chunk-snapshot", "biome_count"))
}

fn verify_snapshot_rejection(
    case: &FrozenCase,
    raw: &RawSnapshot,
    rejection: &Rejection,
) -> Result<(), DispatchError> {
    let Some(expected) = rejection.error else {
        return Ok(());
    };
    if rejection.rule.starts_with("chunk_snapshot.section_")
        || rejection.rule.starts_with("chunk_snapshot.biome_")
    {
        return Ok(());
    }
    let verdict = match rejection.rule {
        "chunk_snapshot.dimension" => Dimension::new(raw.dimension as u8).map(|_| ()),
        "chunk_snapshot.revision_nonzero" => {
            match (
                build_column(case, &raw.sections),
                build_biome_column(case, &raw.biomes),
            ) {
                (Ok(sections), Ok(biomes)) => {
                    snapshot_value(raw, raw.dimension as u8, sections, biomes).map(|_| ())
                }
                _ => Ok(()),
            }
        }
        _ => {
            return Err(classification_conflict(
                case,
                "chunk-snapshot",
                rejection.rule,
            ));
        }
    };
    match verdict {
        Err(error) if error == expected => Ok(()),
        _ => Err(classification_conflict(
            case,
            "chunk-snapshot",
            rejection.rule,
        )),
    }
}

fn snapshot_value(
    raw: &RawSnapshot,
    dimension_id: u8,
    sections: Box<[PalettedSection; SECTIONS_PER_CHUNK]>,
    biomes: Box<[BiomeSection; SECTIONS_PER_CHUNK]>,
) -> Result<ChunkSnapshot, DomainError> {
    ChunkSnapshot::try_new(ChunkSnapshotParts {
        dimension: Dimension::new(dimension_id)?,
        chunk: ChunkPos::new(raw.chunk[0], raw.chunk[1]),
        revision: raw.revision,
        sections,
        biomes,
    })
}

fn construct_snapshot(
    case: &FrozenCase,
    raw: &RawSnapshot,
) -> Result<ChunkSnapshot, DispatchError> {
    let dimension_id = u8::try_from(raw.dimension)
        .map_err(|_| classification_conflict(case, "chunk-snapshot", "dimension"))?;
    let sections = build_column(case, &raw.sections)?;
    let biomes = build_biome_column(case, &raw.biomes)?;
    snapshot_value(raw, dimension_id, sections, biomes)
        .map_err(|_| classification_conflict(case, "chunk-snapshot", ""))
}

fn snapshot_fields(snapshot: &ChunkSnapshot) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert(
        "dimension".to_string(),
        Value::from(snapshot.dimension().get()),
    );
    fields.insert(
        "chunk".to_string(),
        Value::Array(vec![
            Value::from(snapshot.chunk().x()),
            Value::from(snapshot.chunk().z()),
        ]),
    );
    fields.insert("revision".to_string(), normalize_u64(snapshot.revision()));
    fields.insert(
        "sections".to_string(),
        Value::Array(
            snapshot
                .sections()
                .iter()
                .map(|section| Value::Object(section_fields(section)))
                .collect(),
        ),
    );
    fields.insert(
        "biomes".to_string(),
        Value::Array(
            snapshot
                .biomes()
                .iter()
                .map(|biome| Value::Object(biome_fields(biome)))
                .collect(),
        ),
    );
    fields
}

fn snapshot_projection(raw: &RawSnapshot) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert("dimension".to_string(), Value::from(raw.dimension));
    fields.insert(
        "chunk".to_string(),
        Value::Array(vec![Value::from(raw.chunk[0]), Value::from(raw.chunk[1])]),
    );
    fields.insert("revision".to_string(), normalize_u64(raw.revision));
    fields.insert(
        "sections".to_string(),
        Value::Array(
            raw.sections
                .iter()
                .map(|shape| Value::Object(section_shape_fields(shape)))
                .collect(),
        ),
    );
    fields.insert(
        "biomes".to_string(),
        Value::Array(
            raw.biomes
                .iter()
                .map(|shape| Value::Object(biome_shape_fields(shape)))
                .collect(),
        ),
    );
    fields
}

fn biome_fields(biome: &BiomeSection) -> JsonMap {
    if let Some(id) = biome.as_single() {
        let mut fields = JsonMap::new();
        fields.insert("storage".to_string(), Value::String("single".to_string()));
        fields.insert("single".to_string(), Value::from(id.get()));
        return fields;
    }
    if let Some(cells) = biome.as_dense() {
        let mut fields = JsonMap::new();
        fields.insert("storage".to_string(), Value::String("dense".to_string()));
        fields.insert(
            "cells".to_string(),
            Value::Array(cells.iter().map(|id| Value::from(id.get())).collect()),
        );
        return fields;
    }
    unreachable!("BiomeSection has no representation outside single and dense")
}

fn biome_shape_fields(shape: &BiomeShape) -> JsonMap {
    match shape {
        BiomeShape::Single { biome } => {
            let mut fields = JsonMap::new();
            fields.insert("storage".to_string(), Value::String("single".to_string()));
            fields.insert("single".to_string(), Value::from(*biome));
            fields
        }
        BiomeShape::Dense { cells } => {
            let mut fields = JsonMap::new();
            fields.insert("storage".to_string(), Value::String("dense".to_string()));
            fields.insert(
                "cells".to_string(),
                Value::Array(cells.iter().map(|id| Value::from(*id)).collect()),
            );
            fields
        }
    }
}

fn section_fields(section: &PalettedSection) -> JsonMap {
    if let Some(block) = section.as_single() {
        let mut fields = JsonMap::new();
        fields.insert("storage".to_string(), Value::String("single".to_string()));
        fields.insert("single".to_string(), Value::from(block));
        return fields;
    }
    if let Some((bits, palette, packed)) = section.as_indexed() {
        let mut fields = JsonMap::new();
        fields.insert("storage".to_string(), Value::String("indexed".to_string()));
        fields.insert("bits".to_string(), Value::from(bits));
        fields.insert(
            "palette".to_string(),
            Value::Array(palette.iter().map(|id| Value::from(*id)).collect()),
        );
        fields.insert("packed".to_string(), words_value(packed));
        return fields;
    }
    if let Some(packed) = section.as_direct() {
        let mut fields = JsonMap::new();
        fields.insert("storage".to_string(), Value::String("direct".to_string()));
        fields.insert("packed".to_string(), words_value(packed));
        return fields;
    }
    unreachable!("PalettedSection has no representation outside the three accessors")
}

fn section_shape_fields(shape: &SectionShape) -> JsonMap {
    match shape {
        SectionShape::Single { block } => {
            let mut fields = JsonMap::new();
            fields.insert("storage".to_string(), Value::String("single".to_string()));
            fields.insert("single".to_string(), Value::from(*block));
            fields
        }
        SectionShape::Indexed {
            bits,
            palette,
            packed,
        } => {
            let mut fields = JsonMap::new();
            fields.insert("storage".to_string(), Value::String("indexed".to_string()));
            fields.insert("bits".to_string(), Value::from(*bits));
            fields.insert(
                "palette".to_string(),
                Value::Array(palette.iter().map(|id| Value::from(*id)).collect()),
            );
            fields.insert("packed".to_string(), words_value(packed));
            fields
        }
        SectionShape::Direct { packed } => {
            let mut fields = JsonMap::new();
            fields.insert("storage".to_string(), Value::String("direct".to_string()));
            fields.insert("packed".to_string(), words_value(packed));
            fields
        }
    }
}

fn words_value(words: &[u64]) -> Value {
    Value::Array(words.iter().map(|word| normalize_u64(*word)).collect())
}

fn build_change_list(
    case: &FrozenCase,
    raw: &RawChanges,
) -> Result<Box<[BlockChange]>, DispatchError> {
    let mut changes = Vec::with_capacity(raw.changes.len());
    for (index, (position, block)) in raw.changes.iter().enumerate() {
        match BlockChange::try_new(BlockPos::new(position[0], position[1], position[2]), *block) {
            Ok(change) => changes.push(change),
            Err(_) => {
                return Err(classification_conflict(
                    case,
                    "block-changes",
                    &format!("changes[{index}]"),
                ));
            }
        }
    }
    Ok(changes.into_boxed_slice())
}

fn changes_value(
    raw: &RawChanges,
    dimension_id: u8,
    changes: Box<[BlockChange]>,
) -> Result<BlockChanges, DomainError> {
    BlockChanges::try_new(BlockChangesParts {
        dimension: Dimension::new(dimension_id)?,
        chunk: ChunkPos::new(raw.chunk[0], raw.chunk[1]),
        base_revision: raw.base_revision,
        new_revision: raw.new_revision,
        changes,
    })
}

fn block_changes_rejection(raw: &RawChanges) -> Option<Rejection> {
    if let Some(rejection) = dimension_rejection(raw.dimension, "block_changes.dimension") {
        return Some(rejection);
    }
    if raw.base_revision == 0
        || raw.base_revision == u64::MAX
        || raw.new_revision != raw.base_revision + 1
    {
        return Some(Rejection {
            category: "invalid-value",
            rule: "block_changes.revision_transition",
            error: Some(DomainError::InvalidRevision),
        });
    }
    for (position, block) in &raw.changes {
        match BlockChange::try_new(BlockPos::new(position[0], position[1], position[2]), *block) {
            Ok(_) => {}
            Err(DomainError::InvalidBlock) => {
                return Some(Rejection {
                    category: "invalid-enum",
                    rule: "block_changes.block_registered",
                    error: Some(DomainError::InvalidBlock),
                });
            }
            Err(_) => return None,
        }
    }
    let changes: Vec<BlockChange> = raw
        .changes
        .iter()
        .map(|(position, block)| {
            BlockChange::try_new(BlockPos::new(position[0], position[1], position[2]), *block)
                .expect("change already constructed above")
        })
        .collect();
    match changes_value(raw, raw.dimension as u8, changes.into_boxed_slice()) {
        Ok(_) => None,
        Err(DomainError::InvalidBlockY) => Some(Rejection {
            category: "invalid-value",
            rule: "block_changes.position_y_span",
            error: Some(DomainError::InvalidBlockY),
        }),
        Err(DomainError::InvalidBlockChunk) => Some(Rejection {
            category: "invalid-value",
            rule: "block_changes.position_chunk",
            error: Some(DomainError::InvalidBlockChunk),
        }),
        Err(DomainError::InvalidChangeOrder) => Some(Rejection {
            category: "invalid-value",
            rule: "block_changes.strictly_increasing_index",
            error: Some(DomainError::InvalidChangeOrder),
        }),
        Err(_) => None,
    }
}

fn verify_block_changes_rejection(
    case: &FrozenCase,
    raw: &RawChanges,
    rejection: &Rejection,
) -> Result<(), DispatchError> {
    let Some(expected) = rejection.error else {
        return Ok(());
    };
    let verdict = match rejection.rule {
        "block_changes.dimension" => Dimension::new(raw.dimension as u8).map(|_| ()),
        "block_changes.revision_transition"
        | "block_changes.position_y_span"
        | "block_changes.position_chunk"
        | "block_changes.strictly_increasing_index" => {
            let changes = build_change_list(case, raw)?;
            let dimension_id = u8::try_from(raw.dimension)
                .map_err(|_| classification_conflict(case, "block-changes", "dimension"))?;
            changes_value(raw, dimension_id, changes).map(|_| ())
        }
        "block_changes.block_registered" => {
            let mut verdict = Ok(());
            for (position, block) in &raw.changes {
                match BlockChange::try_new(
                    BlockPos::new(position[0], position[1], position[2]),
                    *block,
                ) {
                    Ok(_) => {}
                    Err(error) => {
                        verdict = Err(error);
                        break;
                    }
                }
            }
            verdict
        }
        _ => {
            return Err(classification_conflict(
                case,
                "block-changes",
                rejection.rule,
            ));
        }
    };
    match verdict {
        Err(error) if error == expected => Ok(()),
        _ => Err(classification_conflict(
            case,
            "block-changes",
            rejection.rule,
        )),
    }
}

fn construct_block_changes(
    case: &FrozenCase,
    raw: &RawChanges,
) -> Result<BlockChanges, DispatchError> {
    let changes = build_change_list(case, raw)?;
    let dimension_id = u8::try_from(raw.dimension)
        .map_err(|_| classification_conflict(case, "block-changes", "dimension"))?;
    changes_value(raw, dimension_id, changes)
        .map_err(|_| classification_conflict(case, "block-changes", ""))
}

fn changes_fields(batch: &BlockChanges) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert(
        "dimension".to_string(),
        Value::from(batch.dimension().get()),
    );
    fields.insert(
        "chunk".to_string(),
        Value::Array(vec![
            Value::from(batch.chunk().x()),
            Value::from(batch.chunk().z()),
        ]),
    );
    fields.insert(
        "base_revision".to_string(),
        normalize_u64(batch.base_revision()),
    );
    fields.insert(
        "new_revision".to_string(),
        normalize_u64(batch.new_revision()),
    );
    fields.insert(
        "changes".to_string(),
        Value::Array(
            batch
                .changes()
                .iter()
                .map(|change| {
                    let position = change.position();
                    serde_json::json!({
                        "position": [
                            position.x(),
                            position.y(),
                            position.z(),
                        ],
                        "block": change.block(),
                    })
                })
                .collect(),
        ),
    );
    fields
}

fn changes_projection(raw: &RawChanges) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert("dimension".to_string(), Value::from(raw.dimension));
    fields.insert(
        "chunk".to_string(),
        Value::Array(vec![Value::from(raw.chunk[0]), Value::from(raw.chunk[1])]),
    );
    fields.insert(
        "base_revision".to_string(),
        normalize_u64(raw.base_revision),
    );
    fields.insert("new_revision".to_string(), normalize_u64(raw.new_revision));
    fields.insert(
        "changes".to_string(),
        Value::Array(
            raw.changes
                .iter()
                .map(|(position, block)| {
                    serde_json::json!({
                        "position": [
                            position[0],
                            position[1],
                            position[2],
                        ],
                        "block": block,
                    })
                })
                .collect(),
        ),
    );
    fields
}

fn forget_rejection(raw: &RawForget) -> Option<Rejection> {
    if let Some(rejection) = dimension_rejection(raw.dimension, "forget_chunks.dimension") {
        return Some(rejection);
    }
    if raw.chunks.is_empty() {
        return Some(Rejection {
            category: "invalid-value",
            rule: "forget_chunks.nonempty_positions",
            error: Some(DomainError::InvalidForgetChunks),
        });
    }
    match forget_value(raw, raw.dimension as u8) {
        Ok(_) => None,
        Err(DomainError::InvalidForgetChunks) => Some(Rejection {
            category: "invalid-value",
            rule: "forget_chunks.unique_positions",
            error: Some(DomainError::InvalidForgetChunks),
        }),
        Err(_) => None,
    }
}

fn forget_value(raw: &RawForget, dimension_id: u8) -> Result<ForgetChunks, DomainError> {
    let chunks: Vec<ChunkPos> = raw
        .chunks
        .iter()
        .map(|chunk| ChunkPos::new(chunk[0], chunk[1]))
        .collect();
    ForgetChunks::try_new(ForgetChunksParts {
        dimension: Dimension::new(dimension_id)?,
        chunks: chunks.into_boxed_slice(),
    })
}

fn verify_forget_rejection(
    case: &FrozenCase,
    raw: &RawForget,
    rejection: &Rejection,
) -> Result<(), DispatchError> {
    let Some(expected) = rejection.error else {
        return Ok(());
    };
    let dimension_id = u8::try_from(raw.dimension)
        .map_err(|_| classification_conflict(case, "forget-chunks", "dimension"))?;
    let verdict = match rejection.rule {
        "forget_chunks.dimension" => Dimension::new(dimension_id).map(|_| ()),
        "forget_chunks.nonempty_positions" | "forget_chunks.unique_positions" => {
            forget_value(raw, dimension_id).map(|_| ())
        }
        _ => {
            return Err(classification_conflict(
                case,
                "forget-chunks",
                rejection.rule,
            ));
        }
    };
    match verdict {
        Err(error) if error == expected => Ok(()),
        _ => Err(classification_conflict(
            case,
            "forget-chunks",
            rejection.rule,
        )),
    }
}

fn construct_forget(case: &FrozenCase, raw: &RawForget) -> Result<ForgetChunks, DispatchError> {
    let dimension_id = u8::try_from(raw.dimension)
        .map_err(|_| classification_conflict(case, "forget-chunks", "dimension"))?;
    forget_value(raw, dimension_id).map_err(|_| classification_conflict(case, "forget-chunks", ""))
}

fn forget_fields(forget: &ForgetChunks) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert(
        "dimension".to_string(),
        Value::from(forget.dimension().get()),
    );
    fields.insert(
        "chunks".to_string(),
        Value::Array(
            forget
                .chunks()
                .iter()
                .map(|chunk| Value::Array(vec![Value::from(chunk.x()), Value::from(chunk.z())]))
                .collect(),
        ),
    );
    fields
}

fn forget_projection(raw: &RawForget) -> JsonMap {
    let mut fields = JsonMap::new();
    fields.insert("dimension".to_string(), Value::from(raw.dimension));
    fields.insert(
        "chunks".to_string(),
        Value::Array(
            raw.chunks
                .iter()
                .map(|chunk| Value::Array(vec![Value::from(chunk[0]), Value::from(chunk[1])]))
                .collect(),
        ),
    );
    fields
}

#[test]
fn event_world_execute_38_cases() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    for case in &executed {
        assert_domain_normalized(case);
    }
}

#[test]
fn event_world_comparator_detects_semantic_mutation() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    let accepted = executed
        .into_iter()
        .find(|case| {
            case.actual.get("kind").and_then(|kind| kind.as_str()) == Some("ok")
                && case
                    .actual
                    .get("category")
                    .and_then(|category| category.as_str())
                    == Some("chunk-snapshot")
        })
        .expect("one accepted chunk-snapshot case");

    assert_domain_normalized(&accepted);

    let mut mutated_case = accepted.case;
    let fields = mutated_case
        .normalized
        .get_mut("fields")
        .and_then(|fields| fields.as_object_mut())
        .expect("normalized fields object");
    fields.insert("revision".to_string(), Value::String("999".to_string()));

    let mutated = ExecutedCase {
        case: mutated_case,
        actual: accepted.actual,
    };
    let outcome = std::panic::catch_unwind(|| assert_domain_normalized(&mutated));
    assert!(
        outcome.is_err(),
        "a semantic mutation must fail the normalized comparison"
    );
}

#[test]
fn event_world_corpus_handles_dense_biomes_and_rejects_invalid_biome_ids() {
    let executed = execute_topic(EXPECTED_COUNT, owns, execute).expect("execute topic");
    let seed = executed
        .into_iter()
        .find(|case| case.case.id == "domain.event/1/chunk-snapshot-seed")
        .expect("chunk-snapshot-seed case");

    let mut dense_cells = vec![0u8; BIOMES_PER_SECTION];
    dense_cells[5] = 2;
    let mut dense_case = seed.case.clone();
    dense_case.input_json.as_mut().unwrap()["biomes"][0] = serde_json::json!({
        "storage": 1,
        "single": null,
        "cells": dense_cells,
    });
    let dense_out = execute(&dense_case).expect("dense biome case executes");
    assert_eq!(dense_out["kind"], "ok");
    assert_eq!(dense_out["fields"]["biomes"][0]["storage"], "dense");
    assert_eq!(dense_out["fields"]["biomes"][0]["cells"][5], 2);

    let mut invalid_single = seed.case.clone();
    invalid_single.input_json.as_mut().unwrap()["biomes"][0] = serde_json::json!({
        "storage": 0,
        "single": domain::BIOME_ID_MAX,
        "cells": null,
    });
    let single_err = execute(&invalid_single).expect("invalid single biome executes");
    assert_eq!(single_err["kind"], "error");
    assert_eq!(single_err["category"], "invalid-enum");
    assert_eq!(
        single_err["fields"]["rule"],
        "chunk_snapshot.biome_single_registered"
    );

    let mut invalid_dense = seed.case.clone();
    let mut bad_cells = vec![0u8; BIOMES_PER_SECTION];
    bad_cells[BIOMES_PER_SECTION - 1] = domain::BIOME_ID_MAX;
    invalid_dense.input_json.as_mut().unwrap()["biomes"][3] = serde_json::json!({
        "storage": 1,
        "single": null,
        "cells": bad_cells,
    });
    let dense_err = execute(&invalid_dense).expect("invalid dense biome executes");
    assert_eq!(dense_err["kind"], "error");
    assert_eq!(dense_err["category"], "invalid-enum");
    assert_eq!(
        dense_err["fields"]["rule"],
        "chunk_snapshot.biome_dense_registered"
    );
}
