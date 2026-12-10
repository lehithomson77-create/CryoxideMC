#!/usr/bin/env python3
"""Exports every CryoxideMC icon file from tools/gear_icon.py (64-pixel rusty
chrome gear): the asset-catalog icons (light, dark, tinted), the layered
Icon Composer icon for iOS 26, and branding sizes.

Usage: python3 tools/export_icons.py   (run from the repo root)
"""
import json, os, sys
os.environ.setdefault("GRID", "64")
sys.path.insert(0, os.path.dirname(__file__))
import gear_icon as g
from PIL import Image, ImageOps

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
APPICON = os.path.join(ROOT, "app/Resources/Assets.xcassets/AppIcon.appiconset")
GLASS = os.path.join(ROOT, "app/Resources/AppIcon.icon")
BRAND = os.path.join(ROOT, "branding")
for d in (APPICON, os.path.join(GLASS, "Assets"), BRAND):
    os.makedirs(d, exist_ok=True)

layer = g.gear_layer()                                   # transparent 1024, gear only
light = g.look_image("light")                            # opaque: gear on a white gradient
r, gg, b, a = layer.split()
grey = ImageOps.grayscale(Image.merge("RGB", (r, gg, b)))
tinted = Image.merge("RGBA", (grey, grey, grey, a))

# --- asset catalog (backup icon, and the icon on iOS before 26)
for old in os.listdir(APPICON):
    if old.endswith(".png"):
        os.remove(os.path.join(APPICON, old))
light.convert("RGB").save(os.path.join(APPICON, "icon-light.png"))
layer.save(os.path.join(APPICON, "icon-dark.png"))
tinted.save(os.path.join(APPICON, "icon-tinted.png"))
json.dump({
    "images": [
        {"filename": "icon-light.png", "idiom": "universal", "platform": "ios", "size": "1024x1024"},
        {"appearances": [{"appearance": "luminosity", "value": "dark"}],
         "filename": "icon-dark.png", "idiom": "universal", "platform": "ios", "size": "1024x1024"},
        {"appearances": [{"appearance": "luminosity", "value": "tinted"}],
         "filename": "icon-tinted.png", "idiom": "universal", "platform": "ios", "size": "1024x1024"},
    ],
    "info": {"author": "xcode", "version": 1},
}, open(os.path.join(APPICON, "Contents.json"), "w"), indent=2)

# --- Icon Composer icon (iOS 26: light, dark, tinted and clear looks)
layer.save(os.path.join(GLASS, "Assets", "gear.png"))
icon = {
    "fill-specializations": [
        {"value": {"linear-gradient": ["srgb:0.98824,0.98824,0.98824,1.00000",
                                       "srgb:0.89412,0.90196,0.91765,1.00000"]}},
        {"appearance": "dark", "value": "system-dark"},
    ],
    "groups": [
        {
            "name": "Gear",
            "layers": [
                {
                    "name": "gear",
                    "image-name": "gear.png",
                    "glass": False,
                    "hidden": False,
                    "opacity": 1,
                    "position": {"scale": 1, "translation-in-points": [0, 0]},
                }
            ],
            "lighting": "individual",
            "shadow": {"kind": "none", "opacity": 0.5},
            "specular": True,
            "translucency": {"enabled": False, "value": 0.5},
        }
    ],
    "supported-platforms": {"squares": "shared"},
}
json.dump(icon, open(os.path.join(GLASS, "icon.json"), "w"), indent=2)

# --- branding sizes
light.convert("RGB").save(os.path.join(BRAND, "icon-1024.png"))
light.convert("RGB").resize((512, 512), Image.LANCZOS).save(os.path.join(BRAND, "icon-512-admob.png"))
light.convert("RGB").resize((180, 180), Image.LANCZOS).save(os.path.join(BRAND, "apple-touch-icon-180.png"))
layer.resize((256, 256), Image.NEAREST).save(os.path.join(BRAND, "gear-256-transparent.png"))
layer.resize((64, 64), Image.LANCZOS).save(os.path.join(BRAND, "favicon-64.png"))
print("exported")
