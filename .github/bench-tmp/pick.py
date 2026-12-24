import glob, os, subprocess, wave
root = "LibriSpeech/dev-clean"
ref = {}
for t in glob.glob(root + "/*/*/*.trans.txt"):
    for l in open(t):
        k, v = l.strip().split(" ", 1); ref[k] = v
buckets = {2: (1.5, 3), 5: (4.5, 6), 10: (9, 11), 18: (16, 20)}
got = {b: [] for b in buckets}; used = {b: {} for b in buckets}
os.makedirs("clips", exist_ok=True)
for f in sorted(glob.glob(root + "/*/*/*.flac")):
    k = os.path.basename(f)[:-5]; spk = k.split("-")[0]
    # rough length from the text, exact after conversion
    for b, (lo, hi) in buckets.items():
        if len(got[b]) >= 24 or used[b].get(spk, 0) >= 1: continue
        if not lo * 10 < len(ref[k]) < hi * 18: continue
        out = f"clips/{k}.wav"
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", f, "-ar", "16000", "-ac", "1", "-bitexact", "-map_metadata", "-1", out], check=True)
        w = wave.open(out); s = w.getnframes() / 16000
        if lo <= s <= hi:
            got[b].append((out, ref[k])); used[b][spk] = 1; break
with open("list.txt", "w") as o:
    for b, v in got.items():
        print(b, len(v))
        for p, r in v: o.write(f"{b} {p} {r}\n")
