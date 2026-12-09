use std::collections::{BTreeMap, HashMap, HashSet};

use super::document::{Document, Edit, Token};
use super::slot_codec::{hash_name, invalid};
use super::{EditableField, tf};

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
    readonly: Option<&str>,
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
    let reason = readonly.or_else(|| (!(min..=max).contains(&value)).then_some("out_of_range"));
    Some(Binding {
        info: EditableField {
            value,
            min,
            max,
            label: None,
            decimals,
            readonly: reason.map(str::to_owned),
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
    readonly: Option<&str>,
) {
    if let Some(binding) = token.and_then(|token| field(vec![token], min, max, decimals, readonly))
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
        let mut level_readonly = Some("calculated");
        if let (Some(min), Some(max), Some(locked), Some(disabled)) =
            (minimum, maximum, locked, disabled)
        {
            if min >= 0 && min <= max && max <= 100 {
                level_readonly = (locked || disabled).then_some("story_locked");
                add(
                    fields,
                    "relationship",
                    player.child("$0xab1347a3"),
                    min as f64,
                    max as f64,
                    0,
                    level_readonly,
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
            level_readonly,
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
                let level_readonly = match level.and_then(Token::integer) {
                    Some(0..=2) => "crime_profile_preset",
                    Some(3) => "irredeemable",
                    _ => "out_of_range",
                };
                add(
                    fields,
                    format!("{name}.profileLevel"),
                    level,
                    0.0,
                    3.0,
                    0,
                    Some(level_readonly),
                );
                add(
                    fields,
                    format!("{name}.crime"),
                    row.child("$0x177caa16"),
                    -100.0,
                    4.0,
                    2,
                    (level_readonly == "irredeemable").then_some("irredeemable"),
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
                    if let Some(value) = values[index].integer().filter(|&n| (0..=99).contains(&n))
                    {
                        add(
                            fields,
                            format!("{name}.skill.{index}"),
                            Some(values[index]),
                            value as f64,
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
        if f.readonly
            .as_deref()
            .is_some_and(|reason| reason != "crime_profile_preset" || value != 0.0)
            || !value.is_finite()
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
    Ok(edits)
}
