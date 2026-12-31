"""Pack the chain, clutch and road microphones listed in NOTICES.md."""
from gestures import pack

# Keep the links and mesh of the final drive above the lower engine orders.
pack("chain", 449441, 970, [
    (17.60, 17.92), (19.20, 19.52), (19.84, 20.16), (20.48, 20.80),
    (21.44, 21.76), (21.76, 22.08), (26.56, 26.88), (27.20, 27.52),
    (28.16, 28.48), (29.44, 29.76), (30.40, 30.72), (31.04, 31.36),
], .030, .030)

# A moving engine mic during two take-ups. The clutch is not isolated.
# Limit the bed to the high, sliding part of the sound.
pack("clutch", 881965, 1340, [
    (33.94, 34.17), (34.17, 34.40), (34.40, 34.63), (34.63, 34.86),
    (34.86, 35.09), (113.45, 113.68), (113.68, 113.91), (113.91, 114.14),
    (114.14, 114.37), (114.37, 114.60), (114.60, 114.83),
], .030, .030)

# Compact vehicle rolling over asphalt, with the low engine rumble reduced.
pack("paving", 591079, 190, [
    (7.36, 7.68), (11.52, 11.84), (12.80, 13.12), (23.04, 23.36),
    (27.20, 27.52), (30.08, 30.40), (32.00, 32.32), (34.56, 34.88),
    (72.64, 72.96), (76.80, 77.12), (79.36, 79.68), (80.00, 80.32),
], .030, .030)
