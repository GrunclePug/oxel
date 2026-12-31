# Wind and water recordings

Each of these recordings on Freesound is dedicated to the public domain
under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).

| Bank | Recording | Author | Seconds |
| --- | --- | --- | ---: |
| gusts | [Braddons Lookout Wind Gusts #1](https://freesound.org/people/guyburns/sounds/474894/) | guyburns | 2–30 |
| field | [Wind open field](https://freesound.org/people/Globofonia/sounds/553733/) | Globofonia | 39–63 |
| leaves | [Wind storm gusts trees leaves](https://freesound.org/people/TRP/sounds/573207/) | TRP | 48–72 |
| grass | [Wind in dry tall grass, Arizona](https://freesound.org/people/felix.blume/sounds/666175/) | felix.blume | 50–74 |
| brook | [Natural brook gurgling](https://freesound.org/people/Garuda1982/sounds/639128/) | Garuda1982 | 25–49 |
| river | [River rushing rapids, close](https://freesound.org/people/kyles/sounds/454154/) | kyles | 74–98 |
| rocks | [Bubbling brook, water over rocks](https://freesound.org/people/cinningbao/sounds/365621/) | cinningbao | 20–44 |
| shore | [Lake waves](https://freesound.org/people/Anya_Media/sounds/523392/) | Anya_Media | 53–77 |
| pond | [Rain on pond](https://freesound.org/people/Mjeno/sounds/399281/) | Mjeno | 13–37 |
| rain | [Rain on leaves](https://freesound.org/people/SamsterBirdies/sounds/584272/) | SamsterBirdies | 9–33 |

We used the high-quality MP3 previews. Mix to mono, remove rumble, resample,
compensate for treble lost to interpolation and set one gain per take to
keep the natural changes in level. The open field uses a 1.7 kHz low-pass
on a stretch free of the clicks in the first gusts.

Each bank starts with the number of mixer frames per sample, then signed
eight-bit square roots of pressure. The mixer overlaps different parts of
each take.

To rebuild, decode each preview in a separate directory named for its
Freesound number with `ffmpeg -i source.mp3 -ar 24000 -ac 1 -f f32le source.raw`.
Run [pack.py](pack.py) with NumPy and SciPy from the parent of those directories.

## Water leaving vehicles

The `drips` and `trickles` banks use
[Carwash at night, just after washing with water burble running off, drops](https://freesound.org/people/felix.blume/sounds/685236/)
by felix.blume, [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
We took twelve individual drops and eleven short runs of water from the
first 47 seconds of the [MP3 preview](https://cdn.freesound.org/previews/685/685236_1661766-hq.mp3).
We mixed to mono, reduced the traffic and cricket sounds, faded the ends
and adjusted levels. These banks use the same signed 16-bit PCM and
offset table as the animal calls.

To rebuild, decode the preview into `685236/source.raw` with
`ffmpeg -i 685236/source.mp3 -ar 24000 -ac 1 -f f32le 685236/source.raw`.
Run [runoff.py](runoff.py) with NumPy and SciPy from the parent of
`685236`. It lists the exact cuts.

## Boots in water

These five Freesound recordings are [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
Each bank holds separate gestures in the same 16-bit format as the drops.

| Bank | Recording | Author | Preview |
| --- | --- | --- | --- |
| puddle | [Steps on wet area](https://freesound.org/people/bruno.auzet/sounds/670304/) | bruno.auzet | [MP3](https://cdn.freesound.org/previews/670/670304_11519060-hq.mp3) |
| wading | [Wading in shallow water](https://freesound.org/people/ryansitz/sounds/342932/) | ryansitz | [MP3](https://cdn.freesound.org/previews/342/342932_5800259-hq.mp3) |
| slosh | [Wading through a small river, recording 2](https://freesound.org/people/JW_Audio/sounds/803663/) | JW_Audio | [MP3](https://cdn.freesound.org/previews/803/803663_13183432-hq.mp3) |
| lift | [Splashing footsteps shallow water](https://freesound.org/people/ChristopherJngs/sounds/861369/) | ChristopherJngs | [MP3](https://cdn.freesound.org/previews/861/861369_8154783-hq.mp3) |
| cloth | [Wringing wet cloth into water](https://freesound.org/people/phonoflora/sounds/518475/) | phonoflora | [MP3](https://cdn.freesound.org/previews/518/518475_401348-hq.mp3) |

Decode the previews to mono as above, one numbered directory per source.
Run [boots.py](boots.py) with NumPy and SciPy from their parent directory.
It removes rumble, compensates for interpolation, cuts and fades each
gesture and sets its level with headroom for the peaks.

## Mud and rolling tyres

Each gesture uses a field recording from Freesound. We cut the contact
from the surrounding sounds, reduced handling noise, adjusted levels and
faded each end. The source column links to the recording and its licence.

| Bank | Source | Author | Licence | Preview |
| --- | --- | --- | --- | --- |
| mud-press | [Footsteps_Mountain_Boots_Mud_Mono.wav](https://freesound.org/people/Nox_Sound/sounds/548384/) | Nox_Sound | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | [MP3](https://cdn.freesound.org/previews/548/548384_9250976-hq.mp3) |
| mud-churn | [rubber boots in mud.wav](https://freesound.org/people/bruno.auzet/sounds/670850/) | bruno.auzet | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | [MP3](https://cdn.freesound.org/previews/670/670850_11519060-hq.mp3) |
| mud-pull | [walking through thick wet mud 2.wav](https://freesound.org/people/walthamstow_walker/sounds/543930/) | walthamstow_walker | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | [MP3](https://cdn.freesound.org/previews/543/543930_12143735-hq.mp3) |
| mud-spatter | [LIQMisc_Gurgling And Squelching Sounds.A Puddle In The Forest 1_EM](https://freesound.org/people/newlocknew/sounds/784955/) | newlocknew | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | [MP3](https://cdn.freesound.org/previews/784/784955_5828667-hq.mp3) |
| tread | [Bike tire on dirt road.wav](https://freesound.org/people/SpliceSound/sounds/218301/) | SpliceSound | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | [MP3](https://cdn.freesound.org/previews/218/218301_1480854-hq.mp3) |

Use the same 24 kHz mono decode as for the boots above, with one
directory per source number. Run [mud.py](mud.py) using NumPy and SciPy
from the parent directory. [gestures.py](gestures.py) writes the signed
16-bit PCM takes and their byte offsets.

## Motorcycle chain, clutch and paving

- `chain.bank` uses [Motorcycle chain & gear box.mp3](https://freesound.org/people/What4candles/sounds/449441/) by What4candles, [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
- `clutch.bank` uses [Motorcycle(CFMOTO 450MT) start riding on the road](https://freesound.org/people/W3J/sounds/881965/) by W3J, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The microphone includes the rest of the bike as the clutch takes up at 33.94–35.09 and 113.45–114.83 seconds.
- `paving.bank` uses [Car rolling on asphalt .wav](https://freesound.org/people/orlandorizo/sounds/591079/) by orlandorizo, [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).

We adapted the Freesound previews to mono, high-pass filtered, cut,
levelled and faded each segment. Decode the previews with ffmpeg using
`-ar 24000 -ac 1 -f f32le` to `<sound id>/source.raw`, then run
`running.py` with NumPy and SciPy. The [engine](../../oxel-machine-sound/engines/NOTICES.md)
uses complete four-stroke cycles of two different bikes.
