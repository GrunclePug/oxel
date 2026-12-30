# Playground

Start on foot with `--map playground` or click the map name in the upper left and choose **Playground**. Each `--site` is a different entrance to the same yard. Face up the lanes from the near end.

| Site | Where to try it |
| --- | --- |
| `sprint` | Two 40 m lanes, metre ticks and 5 m splits. Hold Shift and W, reverse with S or cut 5 m left at the centre line. |
| `clearance` | Bars and tunnels. Walk through the 2.03 m opening, and crouch with Q under the 1.65 m and 1.38 m openings. The last pair needs a crawl. |
| `stairs` | Closed garden steps, a return flight, open works stairs and a ship's stair. Read rise × going in mm and clear width in metres. |
| `ramps` | Up and over at 5°, 10°, 20°, 30°, 40° and 50°. Three-metre approaches on asphalt, gravel, sand, dirt, wet sand and mud lead onto surfaces with different grip. |
| `mount` | Kerbs, crates, ledges, fences and walls from 0.10 m to 2.50 m. Steps up to 0.50 m work on foot; higher lips and walls test mounting and climbing. |
| `balance` | Gaps, two beams, stepping stones, uneven paving and loose boards. |
| `grip` | Run onto the blue strip and brake. Try the same stop beside it. |

All fixtures and their lettering are original. The [model builder](../../tools/places/playground.py) makes the faces, collision hulls and signs together. Rebuild with `uv run tools/places/playground.py`. The garden and return steps use the [ADA §504 rise and tread ranges](https://www.access-board.gov/ada/guides/chapter-5-stairways/). The 2.03 m headroom and open 55° stair use dimensions from [OSHA 1910.25](https://www.osha.gov/laws-regs/regulations/standardnumber/1910/1910.25). The 12 cm beam, 1.33 m stone spacing, 0.50 and 0.60 m clearances, and the 1.00 and 1.90 m walls follow the [military pentathlon obstacle dimensions](https://www.cismeurope.org/wp-content/uploads/2020/03/Regulations-Military-Pentathlon-2020.pdf). The rest bracket these examples to test the limits of the person and the surfaces.
