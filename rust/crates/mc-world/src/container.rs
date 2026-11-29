use crate::ItemStack;
use mc_data::recipes::match_crafting;
use mc_data::static_registry_protocol_id;

/// Matches Minecraft 26.3's `net.minecraft.world.inventory.ContainerInput`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerClickType {
    Pickup = 0,
    QuickMove = 1,
    Swap = 2,
    Clone = 3,
    Throw = 4,
    QuickCraft = 5,
    PickupAll = 6,
}

impl ContainerClickType {
    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            0 => Some(Self::Pickup),
            1 => Some(Self::QuickMove),
            2 => Some(Self::Swap),
            3 => Some(Self::Clone),
            4 => Some(Self::Throw),
            5 => Some(Self::QuickCraft),
            6 => Some(Self::PickupAll),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ClickResult {
    pub dropped: Option<ItemStack>,
}

/// Recompute crafting output slot `0` for either 2x2 inventory crafting (slots 1..=4)
/// or 3x3 crafting table (slots 1..=9).
pub fn refresh_crafting_result(slots: &mut [ItemStack], grid_w: usize, grid_h: usize) {
    let n = grid_w * grid_h;
    if slots.len() <= n {
        return;
    }
    let mut ids = [0u16; 9];
    for i in 0..n {
        ids[i] = if slots[1 + i].is_empty() {
            0
        } else {
            slots[1 + i].item_id
        };
    }
    slots[0] = match match_crafting(grid_w, grid_h, &ids[..n]) {
        Some((item_id, count)) => ItemStack::new(item_id, count),
        None => ItemStack::EMPTY,
    };
}

fn can_merge(a: &ItemStack, b: &ItemStack) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && a.item_id == b.item_id
        && !a.has_components()
        && !b.has_components()
}

fn move_into_range(slots: &mut [ItemStack], stack: &mut ItemStack, range: std::ops::Range<usize>) {
    if stack.is_empty() {
        return;
    }
    let max_st = stack.max_stack_size();
    // 1. Merge into existing matching stacks
    for idx in range.clone() {
        if stack.is_empty() {
            return;
        }
        if can_merge(&slots[idx], stack) {
            let space = max_st.saturating_sub(slots[idx].count);
            if space > 0 {
                let take = stack.count.min(space);
                slots[idx].count += take;
                stack.count -= take;
                if stack.count == 0 {
                    *stack = ItemStack::EMPTY;
                }
            }
        }
    }
    // 2. Place into empty slots
    for idx in range {
        if stack.is_empty() {
            return;
        }
        if slots[idx].is_empty() {
            slots[idx] = stack.clone();
            *stack = ItemStack::EMPTY;
        }
    }
}

/// Apply a vanilla container slot click to a flat menu slot view (`slots`) + cursor `carried`.
/// - `top_count`: number of top container slots (e.g., 27 for chest, 3 for furnace, 10 for crafting table, 9 for player inv top)
/// - `crafting_grid`: `Some((2, 2))` for player inventory or `Some((3, 3))` for crafting table (slot 0 = result, 1..=w*h = grid)
/// - `hotbar_start`: index of hotbar slot 0 inside `slots` (36 for player inv, 37 for crafting table, 54 for chest, 30 for furnace)
pub fn apply_container_click(
    slots: &mut [ItemStack],
    carried: &mut ItemStack,
    slot_num: i16,
    button: i8,
    click_type: ContainerClickType,
    top_count: usize,
    crafting_grid: Option<(usize, usize)>,
    hotbar_start: usize,
    is_creative: bool,
) -> ClickResult {
    let mut res = ClickResult::default();

    // Outside-window drop (-999)
    if slot_num == -999 {
        if click_type == ContainerClickType::Pickup && !carried.is_empty() {
            if button == 0 {
                res.dropped = Some(std::mem::take(carried));
            } else if button == 1 {
                let mut one = carried.clone();
                one.count = 1;
                res.dropped = Some(one);
                if carried.count <= 1 {
                    *carried = ItemStack::EMPTY;
                } else {
                    carried.count -= 1;
                }
            }
        }
        return res;
    }

    if slot_num < 0 || (slot_num as usize) >= slots.len() {
        return res;
    }
    let idx = slot_num as usize;

    // Special case: taking from crafting output slot 0!
    if let Some((gw, gh)) = crafting_grid {
        if idx == 0 {
            refresh_crafting_result(slots, gw, gh);
            if slots[0].is_empty() {
                return res;
            }
            match click_type {
                ContainerClickType::Pickup => {
                    let out = slots[0].clone();
                    if carried.is_empty() {
                        *carried = out;
                        consume_crafting_inputs(slots, gw * gh);
                        refresh_crafting_result(slots, gw, gh);
                    } else if can_merge(carried, &out)
                        && carried.count.saturating_add(out.count) <= carried.max_stack_size()
                    {
                        carried.count += out.count;
                        consume_crafting_inputs(slots, gw * gh);
                        refresh_crafting_result(slots, gw, gh);
                    }
                }
                ContainerClickType::QuickMove => {
                    // Craft repeatedly while recipe matches and player inventory has room
                    let inv_start = top_count;
                    let inv_end = (hotbar_start + 9).min(slots.len());
                    for _ in 0..64 {
                        refresh_crafting_result(slots, gw, gh);
                        if slots[0].is_empty() {
                            break;
                        }
                        let mut out = slots[0].clone();
                        let orig = out.count;
                        move_into_range(slots, &mut out, inv_start..inv_end);
                        if out.count == orig {
                            break;
                        }
                        consume_crafting_inputs(slots, gw * gh);
                    }
                    refresh_crafting_result(slots, gw, gh);
                }
                _ => {}
            }
            return res;
        }
    }

    match click_type {
        ContainerClickType::Pickup => {
            if button == 0 {
                // Left click: bundle insert when clicking bundle with item (or item with bundle), else normal swap/merge
                if is_bundle_item(&slots[idx]) && !carried.is_empty() && !is_bundle_item(carried) {
                    if !bundle_try_insert(&mut slots[idx], carried) {
                        std::mem::swap(&mut slots[idx], carried);
                    }
                } else if is_bundle_item(carried) && !slots[idx].is_empty() && !is_bundle_item(&slots[idx]) {
                    if !bundle_try_insert(carried, &mut slots[idx]) {
                        std::mem::swap(&mut slots[idx], carried);
                    }
                } else if carried.is_empty() || slots[idx].is_empty() {
                    std::mem::swap(&mut slots[idx], carried);
                } else if can_merge(&slots[idx], carried) {
                    let max_st = slots[idx].max_stack_size();
                    let space = max_st.saturating_sub(slots[idx].count);
                    let take = carried.count.min(space);
                    slots[idx].count += take;
                    carried.count -= take;
                    if carried.count == 0 {
                        *carried = ItemStack::EMPTY;
                    }
                } else {
                    std::mem::swap(&mut slots[idx], carried);
                }
            } else if button == 1 {
                // Right click: extract from bundle (or insert 1 into bundle), else split half / place 1
                if carried.is_empty() && is_bundle_item(&slots[idx]) {
                    if let Some(popped) = bundle_try_extract(&mut slots[idx]) {
                        *carried = popped;
                    } else {
                        std::mem::swap(&mut slots[idx], carried);
                    }
                } else if !carried.is_empty() && is_bundle_item(&slots[idx]) && !is_bundle_item(carried) {
                    let mut single = carried.clone();
                    single.count = 1;
                    if bundle_try_insert(&mut slots[idx], &mut single) && single.is_empty() {
                        carried.count -= 1;
                        if carried.count == 0 {
                            *carried = ItemStack::EMPTY;
                        }
                    }
                } else if carried.is_empty() {
                    if !slots[idx].is_empty() {
                        let take = slots[idx].count.div_ceil(2);
                        let mut taken = slots[idx].clone();
                        taken.count = take;
                        slots[idx].count -= take;
                        if slots[idx].count == 0 {
                            slots[idx] = ItemStack::EMPTY;
                        }
                        *carried = taken;
                    }
                } else if slots[idx].is_empty() {
                    let mut one = carried.clone();
                    one.count = 1;
                    slots[idx] = one;
                    carried.count -= 1;
                    if carried.count == 0 {
                        *carried = ItemStack::EMPTY;
                    }
                } else if can_merge(&slots[idx], carried)
                    && slots[idx].count < slots[idx].max_stack_size()
                {
                    slots[idx].count += 1;
                    carried.count -= 1;
                    if carried.count == 0 {
                        *carried = ItemStack::EMPTY;
                    }
                } else {
                    std::mem::swap(&mut slots[idx], carried);
                }
            }
        }
        ContainerClickType::QuickMove => {
            if !slots[idx].is_empty() {
                let mut moving = std::mem::take(&mut slots[idx]);
                if idx < top_count {
                    // Move from top container -> player inventory
                    let inv_end = (hotbar_start + 9).min(slots.len());
                    move_into_range(slots, &mut moving, top_count..inv_end);
                } else if top_count > 0 && crafting_grid.is_none() {
                    // Move from player inventory -> chest/barrel/furnace
                    move_into_range(slots, &mut moving, 0..top_count);
                } else if idx >= hotbar_start && idx < hotbar_start + 9 {
                    // Move from hotbar -> main inventory
                    move_into_range(slots, &mut moving, top_count..hotbar_start);
                } else {
                    // Move from main inventory -> hotbar
                    let inv_end = (hotbar_start + 9).min(slots.len());
                    move_into_range(slots, &mut moving, hotbar_start..inv_end);
                }
                slots[idx] = moving;
            }
        }
        ContainerClickType::Swap => {
            if (0..=8).contains(&button) {
                let hb = hotbar_start + button as usize;
                if hb < slots.len() {
                    slots.swap(idx, hb);
                }
            }
        }
        ContainerClickType::Clone => {
            if is_creative && carried.is_empty() && !slots[idx].is_empty() {
                let mut cloned = slots[idx].clone();
                cloned.count = cloned.max_stack_size();
                *carried = cloned;
            }
        }
        ContainerClickType::Throw => {
            if carried.is_empty() && !slots[idx].is_empty() {
                if button == 1 {
                    res.dropped = Some(std::mem::take(&mut slots[idx]));
                } else {
                    let mut one = slots[idx].clone();
                    one.count = 1;
                    res.dropped = Some(one);
                    slots[idx].count -= 1;
                    if slots[idx].count == 0 {
                        slots[idx] = ItemStack::EMPTY;
                    }
                }
            }
        }
        ContainerClickType::PickupAll => {
            if !carried.is_empty() {
                let max_st = carried.max_stack_size();
                for s in slots.iter_mut() {
                    if carried.count >= max_st {
                        break;
                    }
                    if can_merge(carried, s) {
                        let take = (max_st - carried.count).min(s.count);
                        carried.count += take;
                        s.count -= take;
                        if s.count == 0 {
                            *s = ItemStack::EMPTY;
                        }
                    }
                }
            }
        }
        ContainerClickType::QuickCraft => {}
    }

    if let Some((gw, gh)) = crafting_grid {
        refresh_crafting_result(slots, gw, gh);
    }

    res
}

fn consume_crafting_inputs(slots: &mut [ItemStack], n: usize) {
    for i in 1..=n {
        if !slots[i].is_empty() {
            if slots[i].count <= 1 {
                slots[i] = ItemStack::EMPTY;
            } else {
                slots[i].count -= 1;
            }
        }
    }
}

fn bundle_component_id() -> Option<i32> {
    static_registry_protocol_id("minecraft:data_component_type", "minecraft:bundle_contents")
}

/// Returns true if `stack` is any vanilla Bundle item (standard or dyed).
pub fn is_bundle_item(stack: &ItemStack) -> bool {
    if stack.is_empty() {
        return false;
    }
    stack
        .info()
        .map(|i| i.name == "minecraft:bundle" || i.name.ends_with("_bundle"))
        .unwrap_or(false)
}

fn write_varint_vec(buf: &mut Vec<u8>, mut val: i32) {
    let mut u = val as u32;
    loop {
        if (u & !0x7F) == 0 {
            buf.push(u as u8);
            break;
        }
        buf.push(((u & 0x7F) as u8) | 0x80);
        u >>= 7;
    }
    val = u as i32;
    let _ = val;
}

fn read_varint_slice(data: &[u8], off: &mut usize) -> Option<i32> {
    let mut num_read = 0usize;
    let mut result = 0i32;
    loop {
        let b = *data.get(*off)?;
        *off += 1;
        result |= ((b & 0x7F) as i32) << (7 * num_read);
        num_read += 1;
        if num_read > 5 {
            return None;
        }
        if (b & 0x80) == 0 {
            return Some(result);
        }
    }
}

fn decode_bundle_items(bundle: &ItemStack) -> Vec<ItemStack> {
    let Some(comp_id) = bundle_component_id() else {
        return Vec::new();
    };
    let Some((_, bytes)) = bundle.added_components.iter().find(|(id, _)| *id == comp_id) else {
        return Vec::new();
    };
    let mut off = 0usize;
    let Some(len) = read_varint_slice(bytes, &mut off) else {
        return Vec::new();
    };
    if len <= 0 {
        return Vec::new();
    }
    let mut items = Vec::with_capacity((len as usize).min(64));
    for _ in 0..len {
        let Some(cnt) = read_varint_slice(bytes, &mut off) else {
            break;
        };
        if cnt <= 0 {
            continue;
        }
        let Some(item_id) = read_varint_slice(bytes, &mut off) else {
            break;
        };
        let Some(added_cnt) = read_varint_slice(bytes, &mut off) else {
            break;
        };
        let Some(removed_cnt) = read_varint_slice(bytes, &mut off) else {
            break;
        };
        if added_cnt > 0 || removed_cnt > 0 {
            break;
        }
        items.push(ItemStack::new(
            item_id.clamp(0, u16::MAX as i32) as u16,
            cnt.clamp(0, 99) as u8,
        ));
    }
    items
}

fn encode_bundle_items(bundle: &mut ItemStack, items: &[ItemStack]) {
    let Some(comp_id) = bundle_component_id() else {
        return;
    };
    bundle.added_components.retain(|(id, _)| *id != comp_id);
    if items.is_empty() {
        return;
    }
    let mut bytes = Vec::new();
    write_varint_vec(&mut bytes, items.len() as i32);
    for st in items {
        write_varint_vec(&mut bytes, st.count as i32);
        write_varint_vec(&mut bytes, st.item_id as i32);
        write_varint_vec(&mut bytes, 0);
        write_varint_vec(&mut bytes, 0);
    }
    bundle.added_components.push((comp_id, bytes));
}

fn bundle_item_weight_64ths(stack: &ItemStack) -> u32 {
    let max_st = (stack.max_stack_size() as u32).max(1);
    (64 / max_st).max(1)
}

/// Try inserting as many items from `src` into `bundle` within vanilla's 64/64ths weight budget.
/// Returns `true` if `bundle` modified (or attempted insertion on a valid bundle).
pub fn bundle_try_insert(bundle: &mut ItemStack, src: &mut ItemStack) -> bool {
    if !is_bundle_item(bundle) || src.is_empty() || is_bundle_item(src) || src.has_components() {
        return false;
    }
    let mut contents = decode_bundle_items(bundle);
    let used_weight: u32 = contents
        .iter()
        .map(|s| bundle_item_weight_64ths(s) * s.count as u32)
        .sum();
    let per_item = bundle_item_weight_64ths(src);
    let free = 64u32.saturating_sub(used_weight);
    let can_fit = (free / per_item).min(src.count as u32) as u8;
    if can_fit == 0 {
        return false;
    }
    if let Some(existing) = contents
        .iter_mut()
        .find(|s| s.item_id == src.item_id && !s.has_components())
    {
        let room = existing.max_stack_size().saturating_sub(existing.count);
        let add = can_fit.min(room);
        existing.count += add;
        let rem = can_fit - add;
        if rem > 0 {
            contents.insert(0, ItemStack::new(src.item_id, rem));
        }
    } else {
        contents.insert(0, ItemStack::new(src.item_id, can_fit));
    }
    src.count -= can_fit;
    if src.count == 0 {
        *src = ItemStack::EMPTY;
    }
    encode_bundle_items(bundle, &contents);
    true
}

/// Extract the top-most stack from `bundle`, updating its `bundle_contents` component.
pub fn bundle_try_extract(bundle: &mut ItemStack) -> Option<ItemStack> {
    if !is_bundle_item(bundle) {
        return None;
    }
    let mut contents = decode_bundle_items(bundle);
    if contents.is_empty() {
        return None;
    }
    let top = contents.remove(0);
    encode_bundle_items(bundle, &contents);
    Some(top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_data::items::item_by_name;

    #[test]
    fn player_2x2_crafting_and_chest_quick_move() {
        let oak_log = ItemStack::from_name("minecraft:oak_log", 2).unwrap();
        let oak_planks_id = item_by_name("minecraft:oak_planks").unwrap().id;

        let mut slots = vec![ItemStack::EMPTY; 46];
        let mut carried = ItemStack::EMPTY;
        slots[36] = oak_log;

        // Pick up oak logs from hotbar slot 36, right-click 1 into crafting slot 1
        apply_container_click(
            &mut slots,
            &mut carried,
            36,
            0,
            ContainerClickType::Pickup,
            9,
            Some((2, 2)),
            36,
            false,
        );
        assert_eq!(carried.count, 2);

        apply_container_click(
            &mut slots,
            &mut carried,
            1,
            1,
            ContainerClickType::Pickup,
            9,
            Some((2, 2)),
            36,
            false,
        );
        // Output slot 0 must now contain 4 oak_planks!
        assert_eq!(slots[0].item_id, oak_planks_id);
        assert_eq!(slots[0].count, 4);

        // Put remaining log back into slot 36, then click slot 0 to take 4 oak_planks
        apply_container_click(
            &mut slots,
            &mut carried,
            36,
            0,
            ContainerClickType::Pickup,
            9,
            Some((2, 2)),
            36,
            false,
        );
        assert!(carried.is_empty());

        apply_container_click(
            &mut slots,
            &mut carried,
            0,
            0,
            ContainerClickType::Pickup,
            9,
            Some((2, 2)),
            36,
            false,
        );
        assert_eq!(carried.item_id, oak_planks_id);
        assert_eq!(carried.count, 4);
        assert!(slots[1].is_empty());
        assert!(slots[0].is_empty());

        // QuickMove into a 27-slot chest
        let mut chest_menu = vec![ItemStack::EMPTY; 63];
        chest_menu[54] = ItemStack::new(oak_planks_id, 16); // hotbar slot 0
        let mut c2 = ItemStack::EMPTY;
        apply_container_click(
            &mut chest_menu,
            &mut c2,
            54,
            0,
            ContainerClickType::QuickMove,
            27,
            None,
            54,
            false,
        );
        assert!(chest_menu[54].is_empty());
        assert_eq!(chest_menu[0].item_id, oak_planks_id);
        assert_eq!(chest_menu[0].count, 16);
    }

    #[test]
    fn bundle_insert_respects_weight_and_extract_lifo() {
        let mut slots = vec![ItemStack::EMPTY; 46];
        slots[36] = ItemStack::from_name("minecraft:bundle", 1).unwrap();
        let mut carried = ItemStack::from_name("minecraft:diamond", 32).unwrap();

        // Insert 32 diamonds into bundle via left click
        apply_container_click(
            &mut slots,
            &mut carried,
            36,
            0,
            ContainerClickType::Pickup,
            9,
            Some((2, 2)),
            36,
            false,
        );
        assert!(carried.is_empty());
        assert!(slots[36].has_components());

        // Right click empty cursor on bundle -> extracts diamonds back out!
        apply_container_click(
            &mut slots,
            &mut carried,
            36,
            1,
            ContainerClickType::Pickup,
            9,
            Some((2, 2)),
            36,
            false,
        );
        assert_eq!(carried.count, 32);
        assert!(!slots[36].has_components());
    }
}
