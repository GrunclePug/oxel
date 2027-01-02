#!/bin/sh
# Makes every file of ../../crates/oxel-bodies/assets/props/things again: make.sh SCRATCH_FOLDER
# Needs Blender 5.3, uv, curl, unzip and python3. The first time it downloads 400 MB of CC0 scans to
# ~/.cache/terrain-assets, or to $TERRAIN_ASSETS. $RUN goes before each command that takes memory.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
things=$here/../../crates/oxel-bodies/assets/props/things
mkdir -p "$1"
work=$(cd "$1" && pwd)
cache=${TERRAIN_ASSETS:-$HOME/.cache/terrain-assets}
export TERRAIN_ASSETS="$cache"

fetch() { python3 "$here/fetch.py" "$cache/polyhaven/$1" "$2" $3; }
fetch 4k 4k "rock_moss_set_01 rock_moss_set_02 namaqualand_boulders_01 namaqualand_boulder_04 namaqualand_boulder_06"
fetch 2k-models 2k "wooden_picnic_table"
fetch 2k-textures 2k "rough_wood wood_planks_grey granular_concrete mossy_rock"
mkdir -p "$cache/ambientcg/1k"
for name in Granite002A Moss001; do
    [ -d "$cache/ambientcg/1k/$name" ] && continue
    curl -fsSL -o "$work/$name.zip" "https://ambientcg.com/get?file=${name}_1K-JPG.zip"
    unzip -qo "$work/$name.zip" -d "$cache/ambientcg/1k/$name.part"
    mv "$cache/ambientcg/1k/$name.part" "$cache/ambientcg/1k/$name"
done

for step in rocks furniture trailer; do
    ${RUN:-} blender -b --factory-startup --python-exit-code 1 --python "$here/$step.py" -- "$work/baked"
done
${RUN:-} uv run "$here/pack.py" "$work/baked" "$things"
${RUN:-} uv run "$here/check.py" "$things"
