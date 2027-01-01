# A tree under the saw

These are the assumptions of the simulation. This is not a field manual.

## Size-up and cuts

- The [US Forest Service sawyer course, ch. 4](https://www.fs.usda.gov/t-d/pubs/pdfpubs/pdf06672804/ch04.pdf)
  looks at the top, the weight on each side, lean in two planes, wind, obstacles,
  the lay of the ground and a way out. The mass in the game includes the crown.
  Its offset from the foot includes the bend and lean of the drawn stem. Wind
  on the crown adds a moment. The preferred direction is the operator's heading.
  A back lean can take more lift or a side lean more holding wood than is available.
- [OSHA's comparison](https://www.osha.gov/etools/logging/manual-operations/felling/cuts/notches)
  gives 45° for conventional and Humboldt faces, with the sloping face above and
  below respectively and the back cut at least an inch higher. We use the
  open face, 75° (60° down, 15° up), with the back cut level at the apex.
  In this family the opening is at least 70°. A wider mouth closes later.
  The apex is a fifth of the stump diameter in from the front, a chord of
  0.8 diameter. The [hinge guidance](https://www.osha.gov/etools/logging/manual-operations/felling/cuts/hinge)
  gives 80% of breast-height diameter for the length and 10% for thickness.
  The flare at the base generally makes our chord a little longer.
- For thick wood we cap thickness at 30 mm. In
  [Dalarna's hinge tests, figs. 5–9](https://du.diva-portal.org/smash/get/diva2%3A522969/FULLTEXT01.pdf)
  wide hinges took a large moment and broke early. The 30 mm spruce specimen
  cracked at 2°, crushed at 5° and lost its rear fibres at 10°. Thin birch
  bent through 20°. We approximate this with bending stress, progressive loss
  of section with rotation and a limit on extension of the outside fibres.
  These records are for green wood. Frozen wood can break much sooner.
  For the vertical load we use a crushing stress of 45% of the bending
  rupture stress. The [USDA Wood Handbook, ch. 5](https://ww2.arb.ca.gov/sites/default/files/cap-and-trade/protocols/usforest/2011/usfs_wood_handbook_2010.pdf#page=116)
  puts longitudinal compression at about 47% for green spruce. Transverse
  shear can split the trunk at a much smaller load.
- The nominal stump is 15 cm above the high side. The [BC Forest Safety Council
  harvesting guide, p. 49](https://www.bcforestsafe.org/wp-content/uploads/2021/03/WinchAssistHarvesterBMP_compressed.pdf#page=49)
  uses 15 cm above the collar. The [BC waste manual](https://www2.gov.bc.ca/assets/gov/farming-natural-resources-and-industry/forestry/timber-pricing/residue-and-waste/rwp_amend_11.pdf#page=32)
  measures from the high side. Include the 16 cm reach of the throttle
  handle when checking the high ground. At 20° this adds at most 5.8 cm
  above the collar. The kerf takes 9 mm measured normal to the bar.
- [Husqvarna's felling cuts](https://chainsawacademy.husqvarna.com/wp-content/uploads/2018/08/HOW_TO_MAKE_A_FELLING_CUT.pdf)
  distinguish small trees (straight back cut, helped over by a push), larger
  diameters (work from both sides) and front-heavy trees. Cutting in from behind
  can split a forward leaner up the grain, throwing the butt backwards
  (barber chair). A bore establishes the hinge first and leaves a strap behind
  until release. A back lean can close the kerf on the bar. A wedge carries the
  back before the last wood goes. The [wedge lift](https://www.osha.gov/etools/logging/manual-operations/felling/wedges)
  first takes up the width of the kerf. The remaining lift divided by the
  distance to the hinge gives the small angle available to move the crown.
  [Measurements of felling tools](https://pub.epsilon.slu.se/8225/1/Lindroos_et_al_2007_2011-07-05.pdf)
  give about 79 and 490 N m of gravity moment alone on straight 20 and 35 cm pine.
  Heavy trees can require a [mechanical wedge](https://www.eder-maschinenbau.de/en/forestry-equipment/felling-wedges/eder-felling-wedge-ripjack-20/).

## Work and stance

- [Journal of Forest Science 71 (2025), tables 2–3](https://jfs.agriculturejournals.cz/pdfs/jfs/2025/02/01.pdf)
  reports crosscut work in J/cm². With chain 02 tight, spruce took 69.8, pine
  87.6, oak 75.5 and 84.7 at two moisture contents. Rates were 29.3, 24.2,
  27.7 and 25.2 cm²/s. We use the mean of the two oak measurements and
  interpolate by basic density for birch, which the study did not measure.
  This is work at the saw, including losses. Feed spends power times elapsed
  seconds on newly swept area, including the extra area of a sloping cut.
  A short chord or a half-width pass moves faster for the same power.
- [The maker's stance and grip](https://www.husqvarna.com/uk/learn-and-discover/chainsaw-academy/basic-tree-felling/chainsaw-safety-basics/)
  put the left hand around the front handle and the right on the trigger, feet
  apart with one forward. For low work the knees bend. The body is to the side
  of the bar. On a level cut the powerhead is on its side. Once the tree moves
  the operator withdraws the bar and watches the top from a
  [diagonal retreat](https://www.osha.gov/etools/logging/manual-operations/felling/retreat-path)
  about 45° to the rear.
- [Crosscutting](https://www.husqvarna.com/us/discover/chainsaw-academy/basic-tree-felling/how-to-crosscut-a-tree/)
  starts with about a third of the diameter on the compression side, then
  meets it from the tension side. A span between supports has compression
  above, an overhanging end below. [Limbing and bucking](https://www.osha.gov/etools/logging/manual-operations/limbing-bucking)
  also require checking for spring-loaded branches and staying uphill of wood
  that can roll.

## Lodged trees

The [WorkSafe guidance on manual felling, §§21.9–21.10](https://www.worksafe.govt.nz/topic-and-industry/forestry/safe-practice-for-forestry-and-harvesting-operations/part-e-mobile-plant-and-harvesting/21-0-managing-the-risks-manual-tree-felling/)
distinguishes a brush against a neighbour from a tree caught in its crown.
Both can move again. In a [study of lodged Norway spruce, §4](https://www.mdpi.com/1999-4907/11/11/1225)
the support trees stood less than 5.78 m away and the supported stems
were 76–83° above horizontal. This was a sample of hang-ups, not a
distance or lateral offset at which every impact should lodge. In the
simulation the remaining length, contact forces and damage to branches
decide whether a stem stays supported, rebounds or slides clear. The
operator checks for standing trees in the lay before starting a cut.
