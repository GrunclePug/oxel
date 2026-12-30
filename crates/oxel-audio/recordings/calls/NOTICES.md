# Animal calls

The two frog recordings are used under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
These credits and the licence link travel with the banks and any mixes that use them.

| Bank | Recording | Author |
| --- | --- | --- |
| frog | [Atmo_Single_Frog_Frosch_Edited_Uesslingen_Pool_MKH50.wav](https://freesound.org/people/mecderue/sounds/475782/) | mecderue |
| chorus-frog | [Pseudacris maculata, Illinois, 2022](https://www.inaturalist.org/observations/108743611) via [SFX Jar](https://sfxjar.com/animals/tree-frog/) | cassi saari |

The following recordings on Freesound are dedicated to the public domain
under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).

| Bank | Recording | Author |
| --- | --- | --- |
| blackbird | [Blackbird (isolated)](https://freesound.org/people/richwise/sounds/811988/) | richwise |
| great-tit | [20260318_05h05 Albi - Great tit](https://freesound.org/people/Sadiquecat/sounds/849589/) | Sadiquecat |
| robin | [Robin singing](https://freesound.org/people/freemaster2/sounds/784986/) | freemaster2 |
| american-robin | [210504 American Robin, dawn song close](https://freesound.org/people/TRP/sounds/616969/) | TRP |
| white-crown | [210504 White-crowned Sparrow, song calls many](https://freesound.org/people/TRP/sounds/616968/) | TRP |
| chickadee | [200822 Black Capped Chickadee, distant fee bee calls](https://freesound.org/people/TRP/sounds/568804/) | TRP |
| raven | [Raven in Teller, AK](https://freesound.org/people/Raveler1/sounds/170654/) | Raveler1 |
| mallard | [Mallard Duck Quack Flying Away.wav](https://freesound.org/people/WavJunction.com/sounds/456770/) | WavJunction.com |
| tawny | [Tawny owl hooting](https://freesound.org/people/Patrick_Corra/sounds/745208/) | Patrick_Corra |
| horned | [OwlAndTheHarvestMoon.wav](https://freesound.org/people/Sclolex/sounds/363472/) | Sclolex |
| cricket | [200906 Cricket, single close loud, PEC pm.flac](https://freesound.org/people/TRP/sounds/568820/) | TRP |
| grasshopper | [grasshopper-buzz-closeup-skopje.aif](https://freesound.org/people/alfrd_jpn/sounds/264505/) | alfrd_jpn |
| wings | [bird wings flapping.wav](https://freesound.org/people/21100495/sounds/655322/) | 21100495 |

The Lake frog was recorded in Switzerland. Its species was not identified.
The insects and wing beats also stand in for similar animals in both landscapes.

We used the high quality MP3 previews on Freesound and the MP3 of
[iNaturalist sound 372126](https://audio.sfxjar.com/audio/inat-372126.mp3).
Mix each to 24 kHz mono f32le under its recording or observation number
as `source.raw`. Run [pack.py](pack.py) with NumPy and SciPy to extract
individual phrases, filter out rumble and background noise, resample,
match levels and taper both ends. None of these takes loops.

Each bank starts with two bytes giving the mixer frames per sample and
the take count, then a little endian u32 byte offset per take and one
for the end, relative to the first byte of signed 16-bit mono PCM.
