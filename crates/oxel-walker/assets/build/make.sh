#!/bin/sh
# Builds ../person.glb and ../suit.glb again: make.sh <scratch folder>
# Needs Blender 5.3, curl and unzip. Downloads MPFB and the asset packs once,
# about 700 MB, into the folder. Your own Blender stays as it is: this one gets a
# configuration of its own there. Takes a few minutes.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1/blender" "$1/packs"
work=$(cd "$1" && pwd)
export BLENDER_USER_RESOURCES="$work/blender"
cd "$work"

mpfb=https://extensions.blender.org/download/sha256:c075b3e9b94b8e5556a5f03f4653602d02ea306de08126e8f55ed6dee28a2dad/add-on-mpfb-v2.0.18.zip
[ -s mpfb.zip ] || curl -fsSL -o mpfb.zip "$mpfb"
echo "c075b3e9b94b8e5556a5f03f4653602d02ea306de08126e8f55ed6dee28a2dad  mpfb.zip" | sha256sum -c -
blender -b --command extension install-file -r user_default --enable mpfb.zip

for pack in makehuman_system_assets/makehuman_system_assets_cc0 pants02/pants02_ccby shoes03/shoes03_ccby \
    gloves01/gloves01_cc0 hats03/hats03_cc-by skins02/skins02_cc0; do
    name=$(basename $pack)
    [ -d "packs/$name" ] && continue
    curl -fsSL -o "$name.zip" "https://files.makehumancommunity.org/asset_packs/$pack.zip"
    unzip -qo "$name.zip" -d "packs/$name.part" && mv "packs/$name.part" "packs/$name"
done

step() { blender -b "$@"; }
step --python-exit-code 1 --python "$here/body.py" -- "$work/packs" "$work/body.blend"
step body.blend --python-exit-code 1 --python "$here/jacket.py" -- "$work/jacket.blend"
step jacket.blend --python-exit-code 1 --python "$here/dress.py" -- "$work/dressed.blend"
step dressed.blend --python-exit-code 1 --python "$here/bake.py" -- "$here/../person.glb" 2048
step body.blend --python-exit-code 1 --python "$here/suit.py" -- "$work/suited.blend"
step suited.blend --python-exit-code 1 --python "$here/bake.py" -- "$here/../suit.glb" 1024
