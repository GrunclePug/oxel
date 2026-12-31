## engine-sim

```text
Copyright 2022 AngeTheGreat (Ange Yaghi)

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

## simple-2d-constraint-solver

```text
MIT License

Copyright (c) 2022 Ange Yaghi

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## delta-studio

```text
MIT License

Copyright (c) 2020 Ange Yaghi

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Pickup recordings in chevy.bank

- [1953 Studebaker Idle up to 6000rpm](https://freesound.org/people/lonemonk/sounds/238847/) by lonemonk, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The engine is a modified Chevrolet 350. The pull uses 3.25–27.25 and 28.55–32.2 seconds. The closed-throttle sweep uses 32.4–34.2 seconds.
- [Chevrolet Caprice (motor at different speeds & driving away)](https://freesound.org/people/romanholtwick/sounds/391671/) by romanholtwick, [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). The idle and slowing engine use 47.5–59.75 and 12.85–17.25 seconds.

The bank adapts the high-quality MP3 previews. We mixed them to mono,
filtered and levelled the sound, aligned it to crank angle and encoded
overlapping pairs of cycles with eight-bit companding. To rebuild, decode
each preview with ffmpeg using `-ar 48000 -ac 1 -f f32le` to `238847.raw`
and `391671.raw` and run grains.py in the directory with those files.

## Motorcycle recordings in twin.bank

- [XSR700 tickover loop.wav](https://freesound.org/people/richwise/sounds/432304/) by richwise, [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). Seconds 0.35–6.1 supply the 689 cm³ CP2 at idle.
- [Motorcycle(CFMOTO 450MT) start riding on the road](https://freesound.org/people/W3J/sounds/881965/) by W3J, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Seconds 35.28–43.65, 113.02–114.75 and 343–353.15 supply acceleration in gear and take-up. Seconds 70.21–75.9 and 367.53–372 supply overrun. This is a smaller 270° parallel twin.

We adapted the high-quality Freesound previews to mono, reduced wind and
handling noise, aligned pressure to the measured crank phase, levelled
overlapping pairs of complete cycles, and used the pickup's companding.
Decode each preview with ffmpeg using `-ar 48000 -ac 1 -f f32le` to
`432304.raw` and `881965.raw` and run `twin.py` with NumPy and SciPy.
The [running gear](../../oxel-audio/recordings/NOTICES.md) has separate credits.
