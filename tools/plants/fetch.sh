#!/bin/sh
# Downloads the scans that the pages of bark and twigs are made of: `fetch.sh DOWNLOADS`.
set -eu
mkdir -p "$1/acg" "$1/ph" "$1/ref" "$1/cgb/4k"
cd "$1"
get() { [ -s "$2" ] || curl -sSLf -m 300 -A asset-fetch/1.0 "$1" -o "$2"; }

for t in tree_bark_03 japanese_sycamore pine_bark fever_tree_bark palm_tree_bark trident_maple_bark japanese_cedar_bark rough_wood brown_mud; do
    for s in diff nor_gl disp; do
        get "https://dl.polyhaven.org/file/ph-assets/Textures/jpg/2k/$t/${t}_${s}_2k.jpg" "ph/${t}_$s.jpg"
    done
done
for a in Bark001 TreeEnd002 LeafSet009 LeafSet012 LeafSet014 LeafSet016 Foliage001; do
    get "https://ambientcg.com/get?file=${a}_2K-JPG.zip" "acg/$a.zip"
    mkdir -p "acg/$a"
    unzip -qoj "acg/$a.zip" '*Color*' '*NormalGL*' '*Displacement*' '*Opacity*' -d "acg/$a" || [ $? = 11 ]
done
commons="https://commons.wikimedia.org/wiki/Special:FilePath"
get "$commons/Birch%20trunk%20with%20bark%20in%20Norrkila.jpg" ref/full_birch.jpg
get "$commons/Norway%20Spruce%20bark%20detail.jpg" ref/full_spruce.jpg
[ -n "$(ls cgb/4k)" ] || echo "Download the 4K version of https://www.cgbookcase.com/textures/birch-bark-01 in a browser and unpack it into $1/cgb/4k." >&2
