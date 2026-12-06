#!/usr/bin/env python3
"""Generates oxide-core/src/world/blocks.rs: for every block of a game
version, its first state id, how its states are numbered, what kind of block
it is for drawing and collision, and a top and side colour.

Input: a block list from the game's data-generator report, reduced to
{"version", "state_count", "blocks": [{"name", "first_id", "props":
[[name, [values...]], ...]}]}.

Optionally a second file maps block names to {"destroy_time", "requires_correct_tool"}.

Usage: tools/gen_blocks.py blocks-26.3.json [block_behavior.json]
"""
import json, sys

AIR, SOLID, CLEAR, LEAVES, WATER, LAVA, SLAB, HIDDEN, BARRIER = range(9)

NOCUBE = ["sapling", "torch", "sign", "banner", "rail", "button", "pressure_plate", "lever", "redstone_wire",
          "tripwire", "carpet", "door", "fence", "_wall", "pane", "bars", "ladder", "vine", "lichen", "roots",
          "coral", "kelp", "dead_bush", "sugar_cane", "candle", "chain", "lantern", "_head", "skull", "_bed",
          "cake", "campfire", "scaffolding", "cobweb", "lily_pad", "end_rod", "lightning_rod", "pointed_dripstone",
          "amethyst_bud", "amethyst_cluster", "sculk_vein", "spore_blossom", "cave_vines", "nether_sprouts",
          "fungus", "wheat", "carrots", "potatoes", "beetroots", "_stem", "sweet_berry_bush", "cocoa",
          "nether_wart", "frogspawn", "petals", "leaf_litter", "wildflowers", "dandelion", "poppy", "orchid",
          "allium", "bluet", "tulip", "oxeye_daisy", "cornflower", "lily_of_the_valley", "wither_rose",
          "sunflower", "lilac", "rose_bush", "peony", "torchflower", "pitcher", "structure_void", "moving_piston",
          "tripwire_hook", "comparator", "repeater", "daylight_detector", "flower_pot", "potted_", "seagrass",
          "short_grass", "tall_grass", "fern", "bush", "big_dripleaf", "small_dripleaf", "hanging_roots",
          "mangrove_propagule", "glow_berries", "bamboo_sapling", "powder_snow_cauldron", "brewing_stand",
          "bell", "grindstone", "anvil", "hopper", "stonecutter", "lectern", "conduit", "end_portal",
          "nether_portal", "fire", "light", "snow", "turtle_egg", "sniffer_egg", "sea_pickle", "decorated_pot",
          "firefly_bush", "cactus_flower", "eyeblossom", "closed_eyeblossom", "open_eyeblossom", "resin_clump",
          "creaking_heart", "dried_ghast", "copper_golem_statue", "shelf"]
NOT_NOCUBE = ["snow_block", "mushroom_block", "coral_block", "bamboo_block", "bamboo_planks", "bamboo_mosaic",
              "stripped_bamboo_block", "sandstone_wall", "redstone_lamp", "end_portal_frame", "light_blue",
              "light_gray", "glowstone", "sea_lantern", "jack_o_lantern", "nether_wart_block", "warped_wart_block",
              "dried_kelp_block", "sugar_cane_block", "chain_command", "dripstone_block", "snowy",
              "lantern_block", "resin_block", "resin_bricks", "torchflower_crop", "bookshelf"]

DYES = {"white": (233, 236, 236), "orange": (240, 118, 19), "magenta": (189, 68, 179), "light_blue": (58, 175, 217),
        "yellow": (248, 197, 39), "lime": (112, 185, 25), "pink": (237, 141, 172), "gray": (62, 68, 71),
        "light_gray": (142, 142, 134), "cyan": (21, 137, 145), "purple": (121, 42, 172), "blue": (53, 57, 157),
        "brown": (114, 71, 40), "green": (84, 109, 27), "red": (161, 39, 34), "black": (20, 21, 25)}
WOOD = {"oak": (162, 130, 78), "spruce": (114, 84, 48), "birch": (192, 175, 121), "jungle": (160, 115, 80),
        "acacia": (168, 90, 50), "dark_oak": (66, 43, 20), "mangrove": (117, 54, 48), "cherry": (226, 178, 172),
        "pale_oak": (228, 218, 216), "bamboo": (194, 173, 80), "crimson": (101, 48, 70), "warped": (43, 104, 99)}
BARK = {"oak": (109, 85, 50), "spruce": (58, 37, 16), "birch": (216, 215, 210), "jungle": (85, 67, 25),
        "acacia": (103, 96, 86), "dark_oak": (60, 46, 26), "mangrove": (84, 66, 41), "cherry": (54, 33, 44),
        "pale_oak": (88, 80, 78), "crimson": (92, 25, 29), "warped": (58, 58, 77)}
LEAVES_C = {"oak": (59, 122, 32), "spruce": (60, 95, 60), "birch": (106, 140, 58), "jungle": (48, 128, 24),
            "acacia": (77, 122, 30), "dark_oak": (52, 100, 25), "mangrove": (70, 120, 30), "cherry": (230, 170, 200),
            "azalea": (90, 120, 40), "flowering_azalea": (110, 120, 70), "pale_oak": (160, 168, 152)}

NAMED = {
    "stone": (125, 125, 125), "granite": (149, 103, 85), "diorite": (188, 188, 188), "andesite": (136, 136, 136),
    "deepslate": (80, 80, 82), "cobbled_deepslate": (77, 77, 80), "cobblestone": (127, 127, 127),
    "mossy_cobblestone": (110, 118, 94), "bedrock": (85, 85, 85), "dirt": (134, 96, 67),
    "coarse_dirt": (119, 85, 59), "rooted_dirt": (144, 103, 76), "mud": (60, 57, 60), "clay": (160, 166, 179),
    "gravel": (131, 127, 126), "sand": (219, 207, 163), "red_sand": (190, 102, 33), "sandstone": (216, 203, 155),
    "red_sandstone": (186, 99, 29), "snow_block": (249, 254, 254), "ice": (145, 183, 253),
    "packed_ice": (141, 180, 250), "blue_ice": (116, 167, 253), "obsidian": (15, 10, 24),
    "crying_obsidian": (32, 10, 60), "netherrack": (97, 38, 38), "soul_sand": (81, 62, 50),
    "soul_soil": (75, 57, 46), "basalt": (80, 81, 86), "blackstone": (42, 36, 41), "end_stone": (219, 222, 158),
    "glowstone": (171, 131, 84), "bricks": (150, 97, 83), "bookshelf": (117, 94, 59), "tnt": (182, 52, 32),
    "sponge": (195, 192, 74), "wet_sponge": (171, 181, 70), "pumpkin": (198, 118, 24), "melon": (111, 145, 30),
    "hay_block": (166, 136, 38), "coal_block": (16, 15, 15), "iron_block": (220, 220, 220),
    "gold_block": (246, 208, 61), "diamond_block": (98, 237, 228), "emerald_block": (42, 203, 87),
    "lapis_block": (30, 67, 140), "redstone_block": (175, 24, 5), "netherite_block": (66, 61, 63),
    "copper_block": (192, 107, 79), "quartz_block": (235, 229, 222), "prismarine": (99, 156, 151),
    "dark_prismarine": (51, 91, 75), "sea_lantern": (172, 199, 190), "terracotta": (152, 94, 67),
    "magma_block": (142, 63, 31), "moss_block": (89, 109, 45), "tuff": (108, 109, 102), "calcite": (223, 224, 220),
    "amethyst_block": (133, 97, 191), "sculk": (12, 29, 36), "dripstone_block": (134, 107, 92),
    "mycelium": (111, 99, 105), "podzol": (91, 63, 24), "crafting_table": (120, 92, 56),
    "furnace": (110, 110, 110), "chest": (164, 116, 46), "barrel": (134, 100, 58), "cactus": (85, 127, 43),
    "honey_block": (251, 185, 52), "slime_block": (111, 192, 91), "nether_bricks": (44, 21, 26),
    "end_stone_bricks": (218, 224, 162), "purpur_block": (169, 125, 169), "smooth_stone": (159, 159, 159),
    "stone_bricks": (122, 121, 122), "mossy_stone_bricks": (115, 121, 105), "mud_bricks": (137, 103, 79),
    "packed_mud": (142, 106, 79), "grass_block": (134, 96, 67), "dirt_path": (148, 121, 65),
    "farmland": (110, 75, 46), "glass": (200, 220, 230), "tinted_glass": (44, 38, 46),
    "water": (63, 118, 228), "bubble_column": (63, 118, 228), "lava": (207, 92, 20), "barrier": (0, 0, 0),
    "brown_mushroom_block": (149, 111, 81), "red_mushroom_block": (200, 46, 45), "mushroom_stem": (203, 196, 185),
    "note_block": (88, 58, 40), "jukebox": (94, 64, 47), "beacon": (117, 220, 215), "spawner": (36, 46, 62),
    "observer": (98, 98, 98), "dispenser": (110, 110, 110), "dropper": (110, 110, 110), "piston": (110, 104, 92),
    "sticky_piston": (110, 120, 92), "target": (229, 176, 168), "lodestone": (147, 149, 152),
    "respawn_anchor": (75, 26, 144), "smithing_table": (57, 58, 70), "fletching_table": (197, 180, 133),
    "cartography_table": (103, 87, 67), "loom": (142, 119, 91), "composter": (117, 72, 35),
    "beehive": (180, 146, 90), "bee_nest": (202, 160, 74), "blast_furnace": (80, 80, 81), "smoker": (85, 83, 80),
    "enchanting_table": (128, 75, 85), "suspicious_sand": (217, 204, 159), "suspicious_gravel": (127, 121, 119),
    "pale_moss_block": (106, 112, 104), "resin_block": (217, 99, 25), "resin_bricks": (206, 101, 39),
}
GRASS_TOP = {"grass_block": (95, 159, 53), "mycelium": (111, 99, 105), "podzol": (91, 63, 24),
             "crimson_nylium": (130, 31, 31), "warped_nylium": (43, 114, 101)}


def kind_of(name):
    if name in ("air", "cave_air", "void_air"):
        return AIR
    if name in ("water", "bubble_column"):
        return WATER
    if name == "lava":
        return LAVA
    if name == "barrier":
        return BARRIER
    if name.endswith("_leaves"):
        return LEAVES
    if name.endswith("_slab"):
        return SLAB
    if (name == "glass" or name.endswith("_glass") or name == "tinted_glass") and "pane" not in name:
        return CLEAR
    if any(k in name for k in NOT_NOCUBE):
        return SOLID
    if any(k in name for k in NOCUBE):
        return HIDDEN
    return SOLID


def base_word(name):
    for w in sorted(WOOD, key=len, reverse=True):
        if name.startswith(w + "_"):
            return w
    return None


def colours(name):
    """(top, side) colours."""
    if name in GRASS_TOP:
        return GRASS_TOP[name], NAMED.get(name, (134, 96, 67)) if name != "grass_block" else (120, 100, 60)
    if name in NAMED:
        c = NAMED[name]
        return c, c
    for dye in sorted(DYES, key=len, reverse=True):
        if name.startswith(dye + "_"):
            c = DYES[dye]
            if "terracotta" in name:
                c = tuple(int(v * 0.62 + 40) for v in c)
            elif "glass" in name:
                c = tuple(int(v * 0.8 + 50) for v in c)
            return c, c
    w = base_word(name)
    if w:
        if name.endswith("_leaves"):
            c = LEAVES_C.get(w, (60, 120, 40))
            return c, c
        if any(name.endswith(s) for s in ("_log", "_wood", "_stem", "_hyphae")) and not name.startswith("stripped"):
            return WOOD[w], BARK.get(w, WOOD[w])
        if name.endswith("_wart_block"):
            return (115, 2, 2), (115, 2, 2)
        return WOOD[w], WOOD[w]
    if name.startswith("stripped_"):
        w = base_word(name[len("stripped_"):]) or "oak"
        return WOOD[w], WOOD[w]
    for key, c in (("_ore", None), ("deepslate", (80, 80, 82)), ("blackstone", (42, 36, 41)), ("quartz", (235, 229, 222)),
                   ("copper", (192, 107, 79)), ("prismarine", (99, 156, 151)), ("sandstone", (216, 203, 155)),
                   ("andesite", (136, 136, 136)), ("diorite", (188, 188, 188)), ("granite", (149, 103, 85)),
                   ("tuff", (108, 109, 102)), ("brick", (150, 97, 83)), ("purpur", (169, 125, 169)),
                   ("stone", (125, 125, 125)), ("concrete", (128, 128, 128)), ("ice", (145, 183, 253)),
                   ("coral", (200, 80, 120)), ("mud", (137, 103, 79)), ("nether", (60, 20, 24)),
                   ("basalt", (80, 81, 86)), ("amethyst", (133, 97, 191)), ("sculk", (12, 29, 36))):
        if key in name:
            if key == "_ore":
                base = (80, 80, 82) if "deepslate" in name else ((97, 38, 38) if "nether" in name else (125, 125, 125))
                fleck = {"coal": (40, 40, 40), "iron": (216, 175, 147), "gold": (252, 238, 75), "diamond": (92, 219, 213),
                         "emerald": (23, 221, 98), "lapis": (31, 67, 140), "redstone": (170, 0, 0),
                         "copper": (180, 100, 70), "quartz": (225, 218, 210)}
                f = next((v for k, v in fleck.items() if k in name), (200, 200, 200))
                c = tuple(int(base[i] * 0.75 + f[i] * 0.25) for i in range(3))
                return c, c
            if "oxidized" in name:
                c = (82, 162, 132)
            elif "weathered" in name:
                c = (108, 153, 110)
            elif "exposed" in name:
                c = (161, 125, 103)
            else:
                c = c
            return c, c
    return (150, 150, 150), (150, 150, 150)


def rust_str(v):
    return '"' + str(v).replace("\\", "\\\\").replace('"', '\\"') + '"'


def main(path, behavior_path=None):
    d = json.load(open(path))
    behavior = json.load(open(behavior_path)) if behavior_path else {}
    blocks = d["blocks"]
    total = d["state_count"]
    lines = [
        "//! Block table for Minecraft: Java Edition %s (%d block states): each" % (d["version"], total),
        "//! block's first state id, its property value counts (states number the",
        "//! last property fastest), how it is drawn and collides, and colours.",
        "//! Generated by tools/gen_blocks.py; do not edit by hand.",
        "",
        "use super::block::{Block, Kind::*};",
        "",
        "pub const STATE_COUNT: u32 = %d;" % total,
        "",
        "pub static BLOCKS: &[Block] = &[",
    ]
    names = {"AIR", "SOLID", "CLEAR", "LEAVES", "WATER", "LAVA", "SLAB", "HIDDEN", "BARRIER"}
    kind_names = ["Air", "Solid", "Clear", "Leaves", "Water", "Lava", "Slab", "Hidden", "Barrier"]
    for b in blocks:
        name = b["name"]
        k = kind_names[kind_of(name)]
        top, side = colours(name)
        props = "&[" + ", ".join("(%s, &[%s])" % (rust_str(pn), ", ".join(rust_str(v) for v in vals))
                                 for pn, vals in b.get("props", [])) + "]"
        beh = behavior.get(name, {})
        hardness = float(beh.get("destroy_time", 1.0))
        tool = "true" if beh.get("requires_correct_tool") else "false"
        lines.append('    Block { name: "%s", first: %d, default: %d, props: %s, kind: %s, top: [%d, %d, %d], side: [%d, %d, %d], hardness: %s, needs_tool: %s },'
                     % (name, b["first_id"], b.get("default_id", b["first_id"]), props, k, *top, *side, repr(hardness) if "." in repr(hardness) else repr(hardness) + ".0", tool))
    lines.append("];")
    lines.append("")
    out = "oxide-core/src/world/blocks.rs"
    open(out, "w").write("\n".join(lines))
    print("wrote", out, len(blocks), "blocks")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else None)
