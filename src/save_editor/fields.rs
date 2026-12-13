use std::collections::{BTreeMap, HashMap, HashSet};

use super::document::{Document, Edit, Token};
use super::slot_codec::{hash_name, invalid};
use super::{EditableField, tf};

/// Crime profile score range. At `CRIME_MIN` the character is at a breaking point.
const CRIME_MIN: f64 = -100.0;
const CRIME_MAX: f64 = 4.0;
/// Breaking point levels run 0..=3. Level 3 is the permanent one.
const MAX_PROFILE_LEVEL: u8 = 3;

struct Binding<'a> {
    info: EditableField,
    direct: Vec<Token<'a>>,
    mirrors: Vec<Token<'a>>,
}

type Bindings<'a> = BTreeMap<String, Binding<'a>>;

fn field<'a>(
    tokens: Vec<Token<'a>>,
    min: f64,
    max: f64,
    decimals: usize,
    note: Option<&str>,
) -> Option<Binding<'a>> {
    let token = *tokens.first()?;
    let value = if decimals == 0 {
        token.integer()? as f64
    } else {
        token.number()?
    };
    if !tokens.iter().all(|other| other.number() == Some(value)) {
        return None;
    }
    let value = round(value, decimals);
    // The note is informational only. A value outside the known range, a story lock or a
    // breaking point never stops the field from being set to any valid value.
    let reason = note.or_else(|| (!(min..=max).contains(&value)).then_some("out_of_range"));
    Some(Binding {
        info: EditableField {
            value,
            min,
            max,
            label: None,
            decimals,
            note: reason.map(str::to_owned),
        },
        direct: tokens,
        mirrors: Vec::new(),
    })
}

fn add<'a>(
    bindings: &mut Bindings<'a>,
    name: impl Into<String>,
    token: Option<Token<'a>>,
    min: f64,
    max: f64,
    decimals: usize,
    note: Option<&str>,
) {
    if let Some(binding) = token.and_then(|token| field(vec![token], min, max, decimals, note))
    {
        bindings.insert(name.into(), binding);
    }
}

fn round(value: f64, decimals: usize) -> f64 {
    let scale = 10_f64.powi(decimals as i32);
    (value * scale).round() / scale
}

fn hex_value(token: Token<'_>) -> Option<u32> {
    let value = token.quoted().or_else(|| token.child("$data")?.quoted())?;
    u32::from_str_radix(value.strip_prefix("0x")?, 16).ok()
}

fn characters<'a>(doc: &'a Document, fields: &mut Bindings<'a>) {
    if let Some(player) = doc.block(0x22a87829) {
        let minimum = player.child("$0xe32a3fbf").and_then(Token::integer);
        let maximum = player.child("$0x41319109").and_then(Token::integer);
        let locked = player.child("$0x5a51aa09").and_then(Token::boolean);
        let disabled = player.child("$0xa166f47a").and_then(Token::boolean);
        let mut level_note = Some("calculated");
        if let (Some(min), Some(max), Some(locked), Some(disabled)) =
            (minimum, maximum, locked, disabled)
        {
            if min >= 0 && min <= max && max <= 100 {
                level_note = (locked || disabled).then_some("story_locked");
                add(
                    fields,
                    "relationship",
                    player.child("$0xab1347a3"),
                    min as f64,
                    max as f64,
                    0,
                    level_note,
                );
            }
        }
        add(
            fields,
            "relationshipLevel",
            player.child("$0x650b110b"),
            0.0,
            4.0,
            0,
            level_note,
        );
        if let Some(rows) = player.child("$0xdad204f6").and_then(Token::array) {
            for name in ["jason", "lucia"] {
                let mut matches = rows.iter().filter(|row| {
                    row.child("$0xacec22be").and_then(hex_value) == Some(hash_name(name))
                });
                let Some(row) = matches.next() else { continue };
                if matches.next().is_some() {
                    continue;
                }
                let level = row.child("$0x5a5b3473");
                let level_note = match level.and_then(Token::integer) {
                    Some(0..=2) => "linked_crime_profile",
                    Some(3) => "irredeemable",
                    _ => "out_of_range",
                };
                add(
                    fields,
                    format!("{name}.profileLevel"),
                    level,
                    0.0,
                    f64::from(MAX_PROFILE_LEVEL),
                    0,
                    Some(level_note),
                );
                add(
                    fields,
                    format!("{name}.crime"),
                    row.child("$0x177caa16"),
                    CRIME_MIN,
                    CRIME_MAX,
                    2,
                    (level_note == "irredeemable").then_some("irredeemable"),
                );
                let Some(attributes) = row.child("$0x749dbb9e") else {
                    continue;
                };
                if attributes.child("$content").and_then(Token::quoted) != Some("int_array") {
                    continue;
                }
                let Some(values) = attributes.column().filter(|values| values.len() == 37) else {
                    continue;
                };
                add(
                    fields,
                    format!("{name}.ability"),
                    Some(values[24]),
                    0.0,
                    100.0,
                    0,
                    None,
                );
                for index in [9, 10, 13, 15, 19, 20, 35] {
                    if values[index].integer().is_some_and(|n| (0..=99).contains(&n)) {
                        add(
                            fields,
                            format!("{name}.skill.{index}"),
                            Some(values[index]),
                            0.0,
                            99.0,
                            0,
                            None,
                        );
                    }
                }
            }
        }
    }
    if let Some(outfits) = doc
        .block(0x9653b39d)
        .and_then(|block| block.child("$0x32fe6867"))
        .and_then(Token::array)
    {
        for outfit in outfits {
            let Some(id) = outfit.child("$key").and_then(hex_value) else {
                continue;
            };
            let name = match id {
                id if id == hash_name("player_jason") => "jason",
                id if id == hash_name("player_lucia") => "lucia",
                _ => continue,
            };
            if let Some(parts) = outfit.child("$0x5e8a4ee1").and_then(Token::array) {
                for (i, part) in parts.into_iter().enumerate() {
                    if let Some(cap) = part
                        .child("$0x9f8e2fa0")
                        .and_then(Token::number)
                        .filter(|&n| n > 0.0 && n <= 150.0)
                    {
                        add(
                            fields,
                            format!("{name}.armour.{}", i + 1),
                            part.child("$0x45b925e3"),
                            0.0,
                            cap,
                            2,
                            None,
                        );
                    }
                }
            }
        }
    }
}

const CLOCK: [(&str, &str, u8); 3] = [
    ("clockHour", "$0xc8893d05", 23),
    ("clockMinute", "$0xfb8c5018", 59),
    ("clockSecond", "$0xae65d6cb", 59),
];

fn world<'a>(doc: &'a Document, fields: &mut Bindings<'a>) {
    if let (Some(simple), Some(persistent)) = (doc.block(0x765fb4e3), doc.block(0x5399d3f4)) {
        for (name, key, max) in CLOCK {
            if let (Some(first), Some(second)) = (simple.child(key), persistent.child(key)) {
                if let Some(binding) = field(vec![first, second], 0.0, f64::from(max), 0, None) {
                    fields.insert(name.to_owned(), binding);
                }
            }
        }
    }
    if let Some(checkpoint) = doc.block(0xded7dcd6).and_then(|v| v.child("$0x45a134ec")) {
        let key = |name: &str| format!("$0x{:08x}", hash_name(name));
        if let Some(time) = checkpoint.child(&key("TimeOfDayCheckpointData")) {
            add(
                fields,
                "checkpointHour",
                time.child(&key("Hours")),
                0.0,
                23.0,
                0,
                None,
            );
            add(
                fields,
                "checkpointMinute",
                time.child(&key("Minutes")),
                0.0,
                59.0,
                0,
                None,
            );
        }
    }
    add(
        fields,
        "health",
        doc.block(0xe528fe31).and_then(|v| v.child("$0x0834e1d0")),
        1.0,
        250.0,
        2,
        None,
    );
}

fn linked_clock(doc: &Document, changed: &BTreeMap<String, f64>) -> Option<Edit> {
    if !CLOCK.iter().any(|(name, _, _)| changed.contains_key(*name)) {
        return None;
    }
    let simple = doc.block(0x765fb4e3)?;
    let value = |key| -> Option<u32> { simple.child(key)?.integer()?.try_into().ok() };
    let date = chrono::NaiveDate::from_ymd_opt(
        value("$0x9ebbbabf")? as i32,
        value("$0xbb64a995")? + 1,
        value("$0xdbcb068b")?,
    )?;
    let old = date
        .and_hms_opt(value(CLOCK[0].1)?, value(CLOCK[1].1)?, value(CLOCK[2].1)?)?
        .and_utc()
        .timestamp();
    let spawn = doc
        .block(0xec2a7ce9)?
        .child("$0x45a134ec")?
        .child("$0xdee94c27")?
        .child("$0x98775f68")?;
    // Saves can capture these two clocks a second apart.
    let offset = spawn.integer()?.checked_sub(old)?;
    if !(-1..=1).contains(&offset) {
        return None;
    }
    let time = |i: usize| {
        changed
            .get(CLOCK[i].0)
            .map(|n| *n as u32)
            .or_else(|| value(CLOCK[i].1))
    };
    let target = date
        .and_hms_opt(time(0)?, time(1)?, time(2)?)?
        .and_utc()
        .timestamp();
    Some(Edit {
        range: spawn.range(),
        text: target.checked_add(offset)?.to_string(),
    })
}

struct Row<'a> {
    item: u32,
    slot: u32,
    qty: Token<'a>,
    quantity: i64,
    parent: Option<usize>,
    registered: bool,
    equipped: bool,
}

fn inventories(doc: &Document) -> Option<Vec<Vec<Row<'_>>>> {
    let inventory = doc.block(0xd3f59a5e)?;
    let arrays = inventory
        .child("$0x789bdd41")
        .or_else(|| unique_named(inventory, "$0x789bdd41"))?
        .array()?;
    arrays
        .into_iter()
        .map(|owner| {
            let main = owner.child("$0xfc8f2620")?;
            let column = |name| main.child(name)?.column();
            let [ids, parents, items, slots, amounts, flags] = [
                column("$0xb4bfeab1")?,
                column("$0xc5730137")?,
                column("$0xbe8e255c")?,
                column("$0x12ae4287")?,
                column("$0xe3fead7a")?,
                column("$0x63b44f39")?,
            ];
            if [
                parents.len(),
                items.len(),
                slots.len(),
                amounts.len(),
                flags.len(),
            ]
            .into_iter()
            .any(|n| n != ids.len())
            {
                return None;
            }
            let exact =
                |token: Token<'_>| token.quoted().unwrap_or(token.text).parse::<i128>().ok();
            let mut ids_by_value = HashMap::new();
            for (i, token) in ids.into_iter().enumerate() {
                if ids_by_value.insert(exact(token)?, i).is_some() {
                    return None;
                }
            }
            let parent_ids = owner.child("$0xd558e4da")?.column()?;
            let registered: HashSet<_> = owner
                .child("$0xabb1e011")?
                .column()?
                .into_iter()
                .filter_map(Token::integer)
                .collect();
            (0..items.len())
                .map(|i| {
                    let parent = usize::try_from(parents[i].integer()?).ok()?;
                    let parent = ids_by_value.get(&exact(*parent_ids.get(parent)?)?).copied();
                    Some(Row {
                        item: items[i].integer()?.try_into().ok()?,
                        slot: slots[i].integer()?.try_into().ok()?,
                        qty: amounts[i],
                        quantity: amounts[i].integer()?,
                        parent,
                        registered: registered.contains(&((i * 16 + 1) as i64)),
                        equipped: flags[i].boolean()?,
                    })
                })
                .collect()
        })
        .collect()
}

fn ammunition<'a>(inventory: &[Vec<Row<'a>>], fields: &mut Bindings<'a>) {
    for (index, rows) in inventory.iter().enumerate() {
        for (item, cap) in [
            ("pistol", 100),
            ("rifle", 300),
            ("smg", 300),
            ("shotgun", 100),
            ("sniper", 80),
            ("revolver", 100),
        ] {
            let hash = hash_name(&format!("ammo_{item}"));
            let mut found = rows.iter().filter(|row| row.item == hash);
            let Some(row) = found.next() else { continue };
            if found.next().is_some()
                || !row.registered
                || row.equipped
                || row.parent.is_some()
                || row.slot != 2953934914
                || !(1..=cap).contains(&row.quantity)
            {
                continue;
            }
            if let Some(mut binding) = field(vec![row.qty], 1.0, cap as f64, 0, None) {
                binding.info.label = Some(format!("Inventory {index} · {item} ammo"));
                fields.insert(format!("item.{index}.ammo_{item}"), binding);
            }
        }
    }
}

fn find_named<'a>(token: Token<'a>, key: &str, depth: usize, matches: &mut Vec<Token<'a>>) {
    if depth == 0 || matches.len() > 1 || !token.text.starts_with(['{', '[']) {
        return;
    }
    if let Some(members) = token.members() {
        for (name, value) in members {
            if name == key {
                matches.push(value);
            } else {
                find_named(value, key, depth - 1, matches);
            }
        }
    }
}

fn unique_named<'a>(root: Token<'a>, key: &str) -> Option<Token<'a>> {
    let mut found = Vec::new();
    find_named(root, key, 16, &mut found);
    (found.len() == 1).then(|| found[0])
}

fn account_quantities(inventories: &[Vec<Row<'_>>], item: u32) -> Option<Vec<i64>> {
    let mut accounts = inventories.iter().flat_map(|inv| {
        inv.iter()
            .enumerate()
            .filter(move |(_, row)| row.item == item)
            .map(move |(index, root)| (inv, index, root))
    });
    let (rows, index, root) = accounts.next()?;
    if !root.registered || accounts.next().is_some() {
        return None;
    }
    let mut boxes = HashSet::new();
    for (i, row) in rows
        .iter()
        .enumerate()
        .filter(|(i, row)| *i != index && row.parent == Some(index))
    {
        if !row.registered || row.slot != 1490883802 {
            return None;
        }
        boxes.insert(i);
    }
    let mut seen = HashSet::new();
    let mut amounts = Vec::new();
    for row in rows.iter().filter(|r| r.item == 2084597891) {
        let Some(parent) = row.parent.filter(|p| boxes.contains(p)) else {
            continue;
        };
        if !row.registered || !seen.insert(parent) || !(0..=1_000_000).contains(&row.quantity) {
            return None;
        }
        amounts.push(row.quantity);
    }
    Some(amounts)
}

fn known_balance(rows: &[i64], total: i64, value: i64) -> bool {
    if value == total {
        return true;
    }
    let possible: Vec<_> = rows
        .iter()
        .copied()
        .filter(|&n| n > 0 && n <= value)
        .collect();
    if value <= 0 || possible.len() > 16 {
        return false;
    }
    let mut hits = 0;
    let mut ways = Vec::with_capacity(1 << possible.len());
    ways.push(0);
    for price in possible {
        for i in 0..ways.len() {
            let sum = ways[i] + price;
            if sum == value {
                hits += 1;
                if hits > 1 {
                    return false;
                }
            }
            if sum < value {
                ways.push(sum);
            }
        }
    }
    hits == 1
}

fn ledger_balance(doc: &Document, key: &str, expected: i64) -> Option<()> {
    let ledger = unique_named(doc.block(0x6296c122)?, key)?.array()?;
    let mut previous = None::<i64>;
    for entry in ledger {
        let balance = entry.child("$0x818f6f6d")?.integer()?;
        let delta = entry.child("$0xa662d8be")?.integer()?;
        if !(0..=i32::MAX as i64).contains(&balance)
            || i32::try_from(delta).is_err()
            || previous.is_some_and(|n| n + delta != balance)
        {
            return None;
        }
        previous = Some(balance);
    }
    (previous == Some(expected)).then_some(())
}

fn money<'a>(
    doc: &'a Document,
    inventories: &[Vec<Row<'a>>],
    fields: &mut Bindings<'a>,
) -> Option<()> {
    let checking = account_quantities(inventories, 869874572)?;
    let checking_total = checking.iter().sum();
    let savings = account_quantities(inventories, 1019291102)?;
    ledger_balance(doc, "$0x1e1e8a08", checking_total)?;
    ledger_balance(doc, "$0xf4a14422", savings.iter().sum())?;

    let mut stashes = Vec::new();
    let mut cash = Vec::new();
    for rows in inventories {
        for row in rows
            .iter()
            .filter(|r| r.item == 2084597891 && r.slot == 4163145158)
        {
            let parent = &rows[row.parent?];
            if !row.registered
                || !parent.registered
                || parent.slot != 1490883802
                || !(0..=i32::MAX as i64).contains(&row.quantity)
            {
                return None;
            }
            match parent.item {
                4030395321 => stashes.push(row),
                3984562790 => cash.push(row),
                _ => (),
            }
        }
    }
    let [stash] = stashes.as_slice() else {
        return None;
    };
    let table = unique_named(doc.block(0x0635cbd9)?, "$0x97232209")?;
    let ids = table.child("$0x92f37a48")?.column()?;
    let characters = table.child("$0x46be9d78")?.column()?;
    let values = table.child("$0x450ce2f0")?.column()?;
    if ids.len() != characters.len() || ids.len() != values.len() {
        return None;
    }
    let mut stats = BTreeMap::new();
    for ((id, who), value) in ids.into_iter().zip(characters).zip(values) {
        if let Some(id @ (262 | 265 | 274)) = id.integer() {
            i32::try_from(value.integer()?).ok()?;
            if stats.insert((id, who.integer()?), value).is_some() {
                return None;
            }
        }
    }
    let mut candidates = Vec::new();
    let mut mirrors = Vec::new();
    for (&(id, who), &cash_stat) in &stats {
        if id != 265 {
            continue;
        }
        let Some((&bank, &combined)) = stats.get(&(262, who)).zip(stats.get(&(274, who))) else {
            continue;
        };
        let amount = cash_stat.integer()?;
        if combined.integer()? != amount + bank.integer()? + stash.quantity {
            continue;
        }
        mirrors.push((who, combined));
        if !known_balance(&checking, checking_total, bank.integer()?) {
            continue;
        }
        let wallets: Vec<_> = cash
            .iter()
            .copied()
            .filter(|row| row.quantity == amount)
            .collect();
        if let [wallet] = wallets.as_slice() {
            candidates.push((who, Some(*wallet), cash_stat, combined));
        } else if cash.is_empty() && amount == 0 {
            candidates.push((who, None, cash_stat, combined));
        }
    }
    let [(who, wallet, cash_stat, _)] = candidates.as_slice() else {
        return None;
    };
    let mut stash_field = field(
        vec![stash.qty],
        0.0,
        stash.quantity.max(20_000) as f64,
        0,
        None,
    )?;
    stash_field.mirrors = mirrors.iter().map(|&(_, token)| token).collect();
    fields.insert("stash".to_owned(), stash_field);
    if let Some(wallet) = wallet {
        if let Some(mut cash_field) = field(vec![wallet.qty, *cash_stat], 0.0, 20_000.0, 0, None) {
            cash_field.mirrors = mirrors
                .iter()
                .filter_map(|&(id, token)| (id == *who).then_some(token))
                .collect();
            fields.insert("cash".to_owned(), cash_field);
        }
    }
    Some(())
}

fn bindings(doc: &Document) -> Bindings<'_> {
    let mut fields = Bindings::new();
    characters(doc, &mut fields);
    world(doc, &mut fields);
    if let Some(inventories) = inventories(doc) {
        ammunition(&inventories, &mut fields);
        money(doc, &inventories, &mut fields);
    }
    fields
}

pub(super) fn inspect(doc: &Document) -> BTreeMap<String, EditableField> {
    bindings(doc)
        .into_iter()
        .map(|(key, binding)| (key, binding.info))
        .collect()
}

pub(super) fn edits(doc: &Document, changes: &BTreeMap<String, f64>) -> Result<Vec<Edit>, String> {
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let model = bindings(doc);
    let mut edits = Vec::new();
    let mut deltas = BTreeMap::<usize, (Token<'_>, i64)>::new();
    for (name, &value) in changes {
        let binding = model
            .get(name)
            .ok_or_else(|| tf!("Kayıt alanı bu yuvada bulunamadı: {0}", name))?;
        let f = &binding.info;
        if !value.is_finite()
            || !(f.min..=f.max).contains(&value)
            || round(value, f.decimals) != value
        {
            return Err(tf!("Kayıt alanı için geçersiz değer: {0}", name));
        }
        let text = if f.decimals == 0 {
            (value as i64).to_string()
        } else {
            format!("{:.6}", value as f32)
        };
        edits.extend(binding.direct.iter().map(|token| Edit {
            range: token.range(),
            text: text.clone(),
        }));
        for token in &binding.mirrors {
            deltas.entry(token.offset).or_insert((*token, 0)).1 += (value - f.value) as i64;
        }
    }
    for (_, (token, delta)) in deltas {
        let value = token
            .integer()
            .and_then(|n| n.checked_add(delta))
            .filter(|&n| (0..=i32::MAX as i64).contains(&n))
            .ok_or_else(invalid)?;
        edits.push(Edit {
            range: token.range(),
            text: value.to_string(),
        });
    }
    edits.extend(linked_clock(doc, changes));
    edits.extend(linked_profile(&model, changes)?);
    Ok(edits)
}

/// Keeps the crime profile score and its breaking point level consistent. A level above 0
/// goes with a score of `CRIME_MIN`; a higher score means the character is not at a breaking
/// point (a permanent level would otherwise pull the score back). Whichever of the two the
/// user changed wins; the other one follows. Changing both to a contradicting pair is rejected.
fn linked_profile(model: &Bindings<'_>, changes: &BTreeMap<String, f64>) -> Result<Vec<Edit>, String> {
    let mut edits = Vec::new();
    for name in ["jason", "lucia"] {
        let (crime_key, level_key) = (format!("{name}.crime"), format!("{name}.profileLevel"));
        let (Some(crime), Some(level)) = (model.get(&crime_key), model.get(&level_key)) else {
            continue;
        };
        let (new_crime, new_level) = (changes.get(&crime_key), changes.get(&level_key));
        let (follow, text) = match (new_crime, new_level) {
            (Some(&score), Some(&level)) => {
                if level > 0.0 && score > CRIME_MIN {
                    return Err(tf!("Kayıt alanı için geçersiz değer: {0}", level_key));
                }
                continue;
            }
            (Some(&score), None) if score > CRIME_MIN && level.info.value != 0.0 => {
                (level, "0".to_owned())
            }
            (None, Some(&new)) if new > 0.0 && crime.info.value > CRIME_MIN => {
                (crime, format!("{:.6}", CRIME_MIN as f32))
            }
            _ => continue,
        };
        edits.extend(follow.direct.iter().map(|token| Edit {
            range: token.range(),
            text: text.clone(),
        }));
    }
    Ok(edits)
}


#[cfg(test)]
mod tests {
    use super::*;

    const PLAYER: u32 = 0x22a87829;

    fn row(name: &str, level: i64, crime: &str, skill: i64) -> String {
        let skills: Vec<String> = (0..37).map(|i| if i == 9 { skill } else { 1 }.to_string()).collect();
        format!(
            r#"{{"$0xacec22be":"0x{:08x}","$0x5a5b3473":{level},"$0x177caa16":{crime},"$0x749dbb9e":{{"$content":"int_array","$data":[{}]}}}}"#,
            hash_name(name),
            skills.join(",")
        )
    }

    /// A minimal save document with only the character block.
    fn document(jason: (i64, &str), lucia: (i64, &str), story_lock: bool) -> Vec<u8> {
        let player = format!(
            r#"{{"$0xe32a3fbf":0,"$0x41319109":69,"$0x5a51aa09":{story_lock},"$0xa166f47a":false,"$0xab1347a3":30,"$0x650b110b":1,"$0xdad204f6":[{},{}]}}"#,
            row("jason", jason.0, jason.1, 50),
            row("lucia", lucia.0, lucia.1, 50),
        );
        let raw = format!(r#"{{"$0x7a47cb05":{{"$0x{PLAYER:08x}":{player}}}}}"#);
        let body = format!(r#"{{"CodeSaveBlocks":[{raw}],"ScriptSaveBlocks":[]}}"#);
        let start = (16usize + 20).next_multiple_of(16);
        let mut bytes = vec![0u8; start];
        bytes[..8].copy_from_slice(b"JSAV\x03\0\0\0");
        bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        bytes[16..20].copy_from_slice(&PLAYER.to_le_bytes());
        bytes[28..32].copy_from_slice(&((start + body.find(&raw).unwrap()) as u32).to_le_bytes());
        bytes[32..36].copy_from_slice(&(raw.len() as u32).to_le_bytes());
        bytes.extend_from_slice(body.as_bytes());
        bytes.resize(bytes.len().next_multiple_of(16), 0);
        bytes
    }

    fn change(bytes: &[u8], values: &[(&str, f64)]) -> Result<Vec<u8>, String> {
        let doc = Document::parse(bytes.to_vec())?;
        let changes = values.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        doc.rewrite(edits(&doc, &changes)?)
    }

    fn value(bytes: &[u8], key: &str) -> f64 {
        inspect(&Document::parse(bytes.to_vec()).unwrap())[key].value
    }

    #[test]
    fn nothing_is_locked_at_a_permanent_breaking_point() {
        let bytes = document((3, "-100.0"), (3, "-100.0"), true);
        let doc = Document::parse(bytes).unwrap();
        let fields = inspect(&doc);
        for key in ["jason.crime", "jason.profileLevel", "lucia.crime", "lucia.profileLevel"] {
            assert!(fields.contains_key(key), "{key}");
        }
        assert_eq!(fields["jason.crime"].value, -100.0);
        assert_eq!(fields["jason.profileLevel"].value, 3.0);
        assert_eq!(fields["jason.crime"].note.as_deref(), Some("irredeemable"));
        assert_eq!(fields["jason.profileLevel"].note.as_deref(), Some("irredeemable"));
        assert_eq!((fields["jason.crime"].min, fields["jason.crime"].max), (-100.0, 4.0));
        assert_eq!(
            (fields["jason.profileLevel"].min, fields["jason.profileLevel"].max),
            (0.0, 3.0)
        );
        // The story lock on the relationship is a note too.
        assert_eq!(fields["relationship"].note.as_deref(), Some("story_locked"));
    }

    #[test]
    fn crime_score_can_leave_the_permanent_breaking_point_and_resets_the_level() {
        let bytes = document((3, "-100.0"), (3, "-100.0"), false);
        for score in [-99.99, -25.0, 0.0, 4.0] {
            let out = change(&bytes, &[("jason.crime", score)]).unwrap();
            assert_eq!(value(&out, "jason.crime"), score);
            assert_eq!(value(&out, "jason.profileLevel"), 0.0, "{score}");
            // Lucia is untouched.
            assert_eq!(value(&out, "lucia.crime"), -100.0);
            assert_eq!(value(&out, "lucia.profileLevel"), 3.0);
        }
        // Staying at the breaking point keeps the level.
        let out = change(&bytes, &[("jason.crime", -100.0)]).unwrap();
        assert_eq!(value(&out, "jason.profileLevel"), 3.0);
    }

    #[test]
    fn every_level_can_be_set_from_a_permanent_breaking_point() {
        let bytes = document((3, "-100.0"), (3, "-100.0"), false);
        for level in [0.0, 1.0, 2.0, 3.0] {
            let out = change(&bytes, &[("lucia.profileLevel", level)]).unwrap();
            assert_eq!(value(&out, "lucia.profileLevel"), level);
            assert_eq!(value(&out, "lucia.crime"), -100.0);
            assert_eq!(value(&out, "jason.profileLevel"), 3.0);
        }
        // Both together, as the editor sends them when leaving the breaking point.
        let out = change(&bytes, &[("jason.profileLevel", 0.0), ("jason.crime", 4.0)]).unwrap();
        assert_eq!(value(&out, "jason.profileLevel"), 0.0);
        assert_eq!(value(&out, "jason.crime"), 4.0);
    }

    #[test]
    fn a_level_above_zero_pulls_the_score_to_the_breaking_point() {
        let bytes = document((0, "4.0"), (1, "-100.0"), false);
        for level in [1.0, 2.0, 3.0] {
            let out = change(&bytes, &[("jason.profileLevel", level)]).unwrap();
            assert_eq!(value(&out, "jason.profileLevel"), level);
            assert_eq!(value(&out, "jason.crime"), -100.0);
        }
        // Level 0 leaves the score alone.
        let out = change(&bytes, &[("lucia.profileLevel", 0.0)]).unwrap();
        assert_eq!(value(&out, "lucia.profileLevel"), 0.0);
        assert_eq!(value(&out, "lucia.crime"), -100.0);
        // A contradicting pair is rejected rather than saved inconsistent.
        assert!(change(&bytes, &[("jason.profileLevel", 3.0), ("jason.crime", 4.0)]).is_err());
    }

    #[test]
    fn out_of_range_and_fractional_values_are_still_rejected() {
        let bytes = document((3, "-100.0"), (0, "0.0"), false);
        for (key, bad) in [
            ("jason.crime", -100.01),
            ("jason.crime", 4.01),
            ("jason.profileLevel", 4.0),
            ("jason.profileLevel", -1.0),
            ("jason.profileLevel", 1.5),
            ("jason.crime", f64::NAN),
        ] {
            assert!(change(&bytes, &[(key, bad)]).is_err(), "{key} {bad}");
        }
        assert!(change(&bytes, &[("jason.nothing", 1.0)]).is_err());
    }

    #[test]
    fn values_outside_the_known_range_and_story_locked_fields_stay_editable() {
        let bytes = document((7, "-250.0"), (0, "50.0"), true);
        let fields = inspect(&Document::parse(bytes.clone()).unwrap());
        assert_eq!(fields["jason.crime"].note.as_deref(), Some("out_of_range"));
        assert_eq!(fields["lucia.crime"].note.as_deref(), Some("out_of_range"));
        let out = change(
            &bytes,
            &[
                ("jason.crime", -100.0),
                ("lucia.crime", 4.0),
                ("jason.profileLevel", 3.0),
                ("relationship", 60.0),
                ("relationshipLevel", 3.0),
            ],
        )
        .unwrap();
        assert_eq!(value(&out, "jason.crime"), -100.0);
        assert_eq!(value(&out, "jason.profileLevel"), 3.0);
        assert_eq!(value(&out, "lucia.crime"), 4.0);
        assert_eq!(value(&out, "relationship"), 60.0);
        assert_eq!(value(&out, "relationshipLevel"), 3.0);
    }

    #[test]
    fn skills_can_be_lowered_as_well_as_raised() {
        let bytes = document((0, "0.0"), (0, "0.0"), false);
        let fields = inspect(&Document::parse(bytes.clone()).unwrap());
        assert_eq!((fields["jason.skill.9"].min, fields["jason.skill.9"].max), (0.0, 99.0));
        for skill in [0.0, 10.0, 50.0, 99.0] {
            let out = change(&bytes, &[("jason.skill.9", skill)]).unwrap();
            assert_eq!(value(&out, "jason.skill.9"), skill);
        }
        assert!(change(&bytes, &[("jason.skill.9", 100.0)]).is_err());
    }

    #[test]
    fn untouched_bytes_survive_an_edit() {
        let bytes = document((3, "-100.0"), (3, "-100.0"), false);
        let out = change(&bytes, &[("lucia.profileLevel", 0.0)]).unwrap();
        let (before, after) = (Document::parse(bytes).unwrap(), Document::parse(out).unwrap());
        assert_eq!(before.list().len(), after.list().len());
        assert_eq!(inspect(&before)["jason.crime"].value, inspect(&after)["jason.crime"].value);
        assert_eq!(inspect(&after)["lucia.profileLevel"].value, 0.0);
    }
}
