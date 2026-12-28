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
