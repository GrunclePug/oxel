"""Package measured native-resolution grounding frames as standalone playback."""
import base64
import json
from pathlib import Path


def main():
    directory = Path(__file__).resolve().parents[4] / "target/grounding-playback"
    windows = [
        ("Walk start", "slope", 56, 76),
        ("Foot lift", "slope", 124, 136),
        ("Walk start: 2.1 m", "slope-2.1", 56, 76),
        ("Pause and restart: 2.1 m", "slope-2.1", 146, 166),
    ]
    for height, offset in [("1.8", 51), ("2.1", 34), ("2.1", 45)]:
        prefix = f"cancel-{height}-{offset}"
        for label, start, end in [
            ("Turn start", 198, 210),
            ("Cancel turn", 198 + offset, 210 + offset),
            ("Stop walking", 318, 330),
        ]:
            windows.append((f"{label}: {height} m, k={offset}", prefix, start, end))
    sequences = []
    for label, prefix, start, end in windows:
        frames = []
        for tick in range(start, end + 1):
            path = directory / f"{prefix}-{tick:03}.png"
            frames.append("data:image/png;base64," + base64.b64encode(path.read_bytes()).decode())
        sequences.append({"label": label, "start": start, "frames": frames})
    html = """<!doctype html><html><meta charset="utf-8"><title>Grounding playback</title>
<style>body{font:14px var(--font-sans,system-ui);color:var(--foreground,#ddd)}main{max-width:100%}img{display:block;width:384px;height:auto;max-width:100%;image-rendering:pixelated}select,input{max-width:100%}input{width:384px;display:block}button,select{font:inherit;margin:8px 8px 8px 0}p{color:var(--muted-foreground,#888);margin:6px 0}</style>
<main><select id="sequence" aria-label="Sequence"></select><br><img id="frame" width="384" height="216" alt="Measured grounding frame"><input id="scrub" type="range" min="0" value="0" aria-label="Frame"><button id="play">Play</button><select id="rate" aria-label="Playback rate"><option value="60">60 ticks/s</option><option value="30">30 ticks/s</option><option value="15">15 ticks/s</option></select><p id="caption"></p><p>Native 384 × 216. Each sequence plays once; use the slider to inspect individual ticks.</p></main>
<script>
const sequences = DATA;
const selection=document.getElementById('sequence'),frame=document.getElementById('frame'),scrub=document.getElementById('scrub'),play=document.getElementById('play'),rate=document.getElementById('rate'),caption=document.getElementById('caption');
let index=0,playing=false,stamp=0;
sequences.forEach((s,i)=>selection.add(new Option(s.label,i)));
function show(){const s=sequences[Number(selection.value)];scrub.max=s.frames.length-1;scrub.value=index;frame.src=s.frames[index];caption.textContent=`Tick ${s.start+index} · frame ${index+1}/${s.frames.length}`;}
selection.onchange=()=>{playing=false;index=0;play.textContent='Play';show();};
scrub.oninput=()=>{playing=false;index=Number(scrub.value);play.textContent='Play';show();};
play.onclick=()=>{playing=!playing;if(playing){index=0;stamp=performance.now();show();}play.textContent=playing?'Pause':'Play';};
function animate(now){if(playing&&now-stamp>=1000/Number(rate.value)){stamp=now;const s=sequences[Number(selection.value)];if(index+1<s.frames.length){index++;show();}else{playing=false;play.textContent='Play';}}requestAnimationFrame(animate);}show();requestAnimationFrame(animate);
</script></html>""".replace("DATA", json.dumps(sequences))
    output = directory / "index.html"
    output.write_text(html)
    print(f"Wrote {output} ({len(sequences)} sequences)")


if __name__ == "__main__":
    main()
