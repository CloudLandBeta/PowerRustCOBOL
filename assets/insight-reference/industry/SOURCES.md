<!-- SPDX-License-Identifier: Apache-2.0 -->

# The industry reference pack

The tier 1 enrichment providers `industry.naics` and `industry.sic` (spec 118 T11) answer from the two CSV files in this
folder. They are built by `cargo run -p cobolt-insight-files --example build_industry` from the files below. Rebuilding
from the same files gives the same CSVs.

| Built file | SHA-256 |
|---|---|
| `naics.csv` | `2ac7b1e62ee8d01ae8bb11399732812e26182d9356f80ddaa55c7ff030efa3be` |
| `sic.csv` | `6eb6049bb3e39222362d4368d4e00a481b0269cf803103e8d3d36e35b9a83f8b` |

## The United States Census Bureau

- **Licence:** works of the United States government, in the public domain (17 U.S.C. 105).
- **Read:** 2026-12-26.

| File read | From | SHA-256 |
|---|---|---|
| `2-6 digit_2022_Codes.xlsx` | <https://www.census.gov/naics/2022NAICS/> | `be12ba41002803359f49181c9bf33a03fbd08578f4f4a4c0bbad7aadaaea0316` |
| `1987_SIC_to_2002_NAICS.xls` | <https://www.census.gov/naics/concordances/> | `fcb8ad7e4162a4d95c39ebe51c12e8ec20dfa6a31f2e81bf8fb1de08fbedc937` |
| `sic88_97.txt` | <https://www2.census.gov/programs-surveys/cbp/technical-documentation/records-layouts/sic-code-descriptions/> | `2d3fe94c054622ba5e55b23eb63654633bcabb3d750db2846cadf162ea9f4c34` |

## What is in the pack

- `naics.csv`: every code of the North American Industry Classification System of 2022, as the United States uses it,
  from its 20 sectors (`31-33` is one) to its 1,012 industries of six digits.
- `sic.csv`: the Standard Industrial Classification of 1987: its 1,004 industries of four digits, its major groups of
  two and its groups of three.
  - An industry's title is the concordance's, without the notes that say which part of it a row is about.
  - The titles of major groups and groups are those County Business Patterns prints. It counts no farm, railroad, post
    office, household or government office, so those have no groups here, and the titles of their 13 major groups were
    written by hand from the manual, as were the 11 divisions' and the code `9999`.
