# Data Sources

- `janosi-2004.csv`: Free-surface elevation profiles of a 2D dam break over a wet bed (18 mm and 38 mm downstream depths, 0.15 m initial depth) at seven to eight snapshot times — experimental measurements by I. M. Jánosi, D. Jan, K. G. Szabó, and T. Tél (2004), "Turbulent drag reduction in dam-break flows", *Experiments in Fluids* 37(2), 219–229, https://doi.org/10.1007/s00348-004-0804-4, digitised from the photographs by A. J. C. Crespo in [SPHERIC Validation Test 05](https://www.spheric-sph.org/tests/test-05) and converted from cm to m. Licence: none stated by SPHERIC; measured values with citation (Jánosi et al. 2004 and SPHERIC Test 05).
- `kleefsman-2005.csv`: Water depth time series at four probes (`h1_m` to `h4_m`) for a 3D dam break onto a rectangular box — MARIN experimental measurements published by K. M. T. Kleefsman, G. Fekken, A. E. P. Veldman, B. Iwanowski, and B. Buchner (2005), "A Volume-of-Fluid based simulation method for wave impact problems", *Journal of Computational Physics* 206(1), 363–393, https://doi.org/10.1016/j.jcp.2004.12.007, distributed in [SPHERIC Validation Test 02](https://www.spheric-sph.org/tests/test-02). Licence: none stated by SPHERIC; measured values with citation (Kleefsman et al. 2005 and MARIN / SPHERIC Test 02).
- `sphere-heave.csv` uses the [supplementary measurements](https://mdpi-res.com/d_attachment/energies/energies-14-00269/article_deploy/energies-14-00269-s001.zip)
  from the authors of [Highly Accurate Experimental Heave Decay Tests with a Floating Sphere](https://doi.org/10.3390/en14020269),
  *Energies* 14 (2021), 269, © the authors, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
  Columns `t` and `x3` from `Datafile/Experimental results/05D_Measured1_Raw.txt`,
  run 1 at 0.5 diameter release. Every twentieth sample from release to 6 s
  (40 ms interval) plus the crest at 1.602 s. No amplitude changes or filtering.
