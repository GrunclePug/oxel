#!/bin/sh
# Builds ../person.glb, ../body.glb, ../suit.glb and ../detail again: make.sh <scratch folder>
# Needs Blender 5.3, curl, unzip and uv, and 12 GB of memory. Downloads MPFB and the
# asset packs once into the folder. Your own Blender stays as it is: this one gets a
# configuration of its own there. Takes a quarter of an hour.
#
# Two things have to be put there by hand first, as <scratch folder>/backpack.glb and
# <scratch folder>/einar_v1.zip. ../ATTRIBUTION.md says where all of it comes from.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1/blender" "$1/packs"
work=$(cd "$1" && pwd)
export BLENDER_USER_RESOURCES="$work/blender"
cd "$work"
[ -s backpack.glb ] || { echo "put the scan of the rucksack at $work/backpack.glb first" >&2; exit 1; }
[ -d einar ] || [ -s einar_v1.zip ] || {
    echo "put einar_v1.zip from https://studio.blender.org/characters/einar/v1/ into $work first" >&2
    exit 1
}

mpfb=https://extensions.blender.org/download/sha256:c075b3e9b94b8e5556a5f03f4653602d02ea306de08126e8f55ed6dee28a2dad/add-on-mpfb-v2.0.18.zip
[ -s mpfb.zip ] || curl -fsSL -o mpfb.zip "$mpfb"
echo "c075b3e9b94b8e5556a5f03f4653602d02ea306de08126e8f55ed6dee28a2dad  mpfb.zip" | sha256sum -c -
blender -b --command extension install-file -r user_default --enable mpfb.zip

for pack in makehuman_system_assets/makehuman_system_assets_cc0 shoes03/shoes03_ccby \
    gloves01/gloves01_cc0 skins02/skins02_cc0; do
    name=$(basename $pack)
    [ -d "packs/$name" ] && continue
    curl -fsSL -o "$name.zip" "https://files.makehumancommunity.org/asset_packs/$pack.zip"
    unzip -qo "$name.zip" -d "packs/$name.part" && mv "packs/$name.part" "packs/$name"
done
[ -d einar ] || { unzip -qo einar_v1.zip -d einar.part && mv einar.part einar; }

step() { blender -b "$@"; }
# His rig runs scripts of its own. Nothing else here does.
step --enable-autoexec einar/einar_release_v1.blend --python-exit-code 1 --python "$here/undress.py" -- "$work/clothes.blend"
step clothes.blend --python-exit-code 1 --python "$here/cut.py" -- "$work/cut.blend" 2048
step --factory-startup --python-exit-code 1 --python "$here/pack.py" -- "$work/backpack.glb" "$work/pack.blend"
step --python-exit-code 1 --python "$here/body.py" -- "$work/packs" "$work/body.blend"
step body.blend --python-exit-code 1 --python "$here/tailor.py" -- "$work/cut.blend" "$work/pack.blend" "$work/fine.blend"
step fine.blend --python-exit-code 1 --python "$here/bake.py" -- "$here/../person.glb" 2048
step body.blend --python-exit-code 1 --python "$here/shorts.py" -- "$work/shorts.blend"
step shorts.blend --python-exit-code 1 --python "$here/bake.py" -- "$here/../body.glb" 2048
step body.blend --python-exit-code 1 --python "$here/suit.py" -- "$work/suited.blend"
step suited.blend --python-exit-code 1 --python "$here/bake.py" -- "$here/../suit.glb" 1024
uv run --no-project --with pillow --with numpy python "$here/weaves.py" "$work/einar/textures" "$here/../detail"
