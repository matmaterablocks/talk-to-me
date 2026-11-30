"""Downloads the speech models in config.json (the main model plus the Accurate/Fast presets)
so the first launch and the first speed switch are quick.
With --cpu (no NVIDIA GPU) it first sets config.json up for the CPU, unless that was already done."""
import json
import sys
from pathlib import Path

cfg, readable = {}, True
p = Path(__file__).resolve().parent / "config.json"
if p.exists():
    try:
        cfg = json.loads(p.read_text(encoding="utf-8"))
    except Exception as e:
        readable = False  # never overwrite a config.json someone is part way through editing
        print("Could not read config.json:", e, flush=True)

if "--cpu" in sys.argv and readable and "speed_presets" not in cfg:
    # No NVIDIA GPU: large-v3-turbo would take several seconds per take on the CPU, so use small models.
    cfg.update({"device": "cpu", "model": "small.en", "speed_presets": {"Accurate": "small.en", "Fast": "base.en"}})
    p.write_text(json.dumps(cfg, indent=2), encoding="utf-8")
    print("No NVIDIA GPU: set up to run on the CPU with small.en (Accurate) and base.en (Fast).", flush=True)

names = [cfg.get("model", "large-v3-turbo")]
presets = cfg.get("speed_presets")
names += list(presets.values()) if isinstance(presets, dict) else ["large-v3-turbo", "small.en"]
if cfg.get("device", "auto") != "cpu":
    names.append("tiny.en")  # keeps the GPU awake while you talk

from faster_whisper.utils import download_model

for name in dict.fromkeys(names):
    print("Downloading", name, "...", flush=True)
    print("  ready at", download_model(name), flush=True)
sys.exit(0)
