<!-- SPDX-License-Identifier: Apache-2.0 -->

# The geographic reference pack

The tier 1 enrichment providers `geo.country` and `geo.subdivision` (spec 118 T10) answer from the two CSV files in
this folder. Both are built by `cargo run -p cobolt-insight --example build_reference` from the files below.
Rebuilding from the same files gives the same CSVs.

| Built file | SHA-256 |
|---|---|
| `countries.csv` | `87b79e03ac45f242859a82b846ee4c70bf1f57593b4b5d6a8114c7750556c02e` |
| `subdivisions.csv` | `19aef6f96bf741f1615493406d235f6e8583512e9137c9bd0eadf1cd45640859` |

## Unicode CLDR 49

- **Licence:** Unicode License v3 (`Unicode-3.0`), in `LICENSE-Unicode.txt` beside this file. It asks that its notice
  go with every copy of the data. That is this folder, and the product's `THIRD_PARTY_NOTICES.md`.
- **Release:** the `49.0.0` tag of <https://github.com/unicode-org/cldr-json>, read 2026-12-20.
- **Gives:** the 3-letter and numeric codes, the UN M49 region and subregion, each country's current currency, its
  name in English, Spanish, Portuguese, Japanese, Chinese and French, and the ISO 3166-2 subdivisions' English names.

| File read (under `cldr-json/` at the tag) | SHA-256 |
|---|---|
| `cldr-core/supplemental/codeMappings.json` | `e046ac4c62c07f0949cc02a55fe55d4f0a1817d7d5c9b977a77e9b8298cd46c7` |
| `cldr-core/supplemental/territoryContainment.json` | `9d124223e0005038b3ce0b9c2b80f8f30f221658373768aaa98bc28b3cdd9beb` |
| `cldr-core/supplemental/currencyData.json` | `c187138fb1a91508056924caa7e11a63d4d579c2f34176949afa817f7ed63715` |
| `cldr-localenames-full/main/en/territories.json` | `1326fb3bcdf8b8cf63df73ea02ea7f8bf7a8362cbb60bd12bcdb53f3ad22bf04` |
| `cldr-localenames-full/main/es/territories.json` | `027b9c91d4e923d506b404415648691ef41ebde721aa454cee4d9f7f66b3ea62` |
| `cldr-localenames-full/main/pt/territories.json` | `89604c7cd2eecc83c7a7f65129e7e6fe70a04f2d52263345530d714146f99ee8` |
| `cldr-localenames-full/main/ja/territories.json` | `2e9976a1d5e6a02e48b5a5c18987bd6246b0a21369513386bb5874a6887056d2` |
| `cldr-localenames-full/main/zh/territories.json` | `18f1426f1e8981a671517a4857a8d4e56060909906c4cfd9b9a43a8a18b9ab6f` |
| `cldr-localenames-full/main/fr/territories.json` | `42d67b78cb74ffe87380db1d702d06be995c3082d7f711ffd6e75a721133c5e0` |
| `cldr-subdivisions-full/subdivisions/en/en.json` | `5e0245bee8bc8b845ddc6c9f7e03f21ddd9d9c486326a90372fd99a8a76268b2` |
| `LICENSE` (the repository's) | `220ba0e1c43b99530d2d5bdb892a99dca0989414f51ab695ecd90163eaa1ec3b` |

## The IANA time zone database, release 2026f

- **Licence:** public domain.
- **Gives:** the list of ISO 3166-1 countries, a second English name where it differs from CLDR's, and each country's
  time zones. A country with one zone gets it as `time_zone`. A country with several gets none there, since neither
  source names a main one; all of them are in `time_zones`.

| File read | SHA-256 |
|---|---|
| `iso3166.tab` | `837c80785080c8433fd9d4ea87e78f161ac7a40389301c5153d4f90198baeb2a` |
| `zone.tab` | `e2e8e31c4e10f44576c79345e76060591dbb3eef6ce14e006afc8a373caa9593` |

## What is in the pack

- A country is a territory of ISO 3166-1 that M49 places, plus Kosovo as `XK` (CLDR's code, used by most data).
  Groupings such as the European Union are not countries.
- A subdivision's code is ISO 3166-2's (`BR-SP`), from CLDR's (`brsp`).
