<!-- SPDX-License-Identifier: Apache-2.0 -->

# The geographic reference pack

The tier 1 enrichment providers `geo.country` and `geo.subdivision` (spec 118 T10) answer from the two CSV files in
this folder, `geo.coordinates` from them and `places.txt`, and the Visual Insights map draws the areas of
`boundaries.txt` (the last two sections). The CSV files are built by `cargo run -p cobolt-insight --example build_reference` from the files below.
Rebuilding from the same files gives the same CSVs.

| Built file | SHA-256 |
|---|---|
| `countries.csv` | `fa472817e5d5acc9fd5138ba4fbddc179b00848756dd03d2dc75ebf5a53aadc7` |
| `subdivisions.csv` | `19aef6f96bf741f1615493406d235f6e8583512e9137c9bd0eadf1cd45640859` |
| `boundaries.txt` | `0ae18ff88524ec4dcc1db86c77d0a9b3cb41ddc83333cd828666ee0fb57f47b5` |
| `places.txt` | `52860c62012515769c89d0e0e866ef11e6bf3b109946a12e702b9fdff654233f` |

## Unicode CLDR 49

- **Licence:** Unicode License v3 (`Unicode-3.0`), in `LICENSE-Unicode.txt` beside this file. It asks that its notice
  go with every copy of the data. That is this folder, and the product's `THIRD_PARTY_NOTICES.md`.
- **Release:** the `49.0.0` tag of <https://github.com/unicode-org/cldr-json>, read 2026-12-20 (the metazone files
  and the 26 more languages 2026-12-21).
- **Gives:** the 3-letter and numeric codes, the UN M49 region and subregion, each country's current currency, its
  name in English, Spanish, Portuguese, Japanese, Chinese and French, the ISO 3166-2 subdivisions' English names, the
  main time zone of some countries with several, and the country's names in 26 more languages, for matching only:
  Arabic, Bengali, Catalan, Czech, Danish, German, Greek, Persian, Finnish, Hebrew, Hindi, Hungarian, Indonesian,
  Italian, Korean, Malay, Norwegian Bokmål, Dutch, Polish, Romanian, Russian, Swedish, Thai, Turkish, Ukrainian and
  Vietnamese.

| File read (under `cldr-json/` at the tag) | SHA-256 |
|---|---|
| `cldr-core/supplemental/codeMappings.json` | `e046ac4c62c07f0949cc02a55fe55d4f0a1817d7d5c9b977a77e9b8298cd46c7` |
| `cldr-core/supplemental/territoryContainment.json` | `9d124223e0005038b3ce0b9c2b80f8f30f221658373768aaa98bc28b3cdd9beb` |
| `cldr-core/supplemental/currencyData.json` | `c187138fb1a91508056924caa7e11a63d4d579c2f34176949afa817f7ed63715` |
| `cldr-core/supplemental/metaZones.json` | `636f6a10e446af672cb45767a8f7d0093a9d45ccf6e0c9c6a62c22e8d89f3861` |
| `cldr-core/supplemental/primaryZones.json` | `8cfa8a8427725fd35924a97561ea38d5a6461c945d4da89b6a3fa8d2ad8b0f19` |
| `cldr-localenames-full/main/en/territories.json` | `1326fb3bcdf8b8cf63df73ea02ea7f8bf7a8362cbb60bd12bcdb53f3ad22bf04` |
| `cldr-localenames-full/main/es/territories.json` | `027b9c91d4e923d506b404415648691ef41ebde721aa454cee4d9f7f66b3ea62` |
| `cldr-localenames-full/main/pt/territories.json` | `89604c7cd2eecc83c7a7f65129e7e6fe70a04f2d52263345530d714146f99ee8` |
| `cldr-localenames-full/main/ja/territories.json` | `2e9976a1d5e6a02e48b5a5c18987bd6246b0a21369513386bb5874a6887056d2` |
| `cldr-localenames-full/main/zh/territories.json` | `18f1426f1e8981a671517a4857a8d4e56060909906c4cfd9b9a43a8a18b9ab6f` |
| `cldr-localenames-full/main/fr/territories.json` | `42d67b78cb74ffe87380db1d702d06be995c3082d7f711ffd6e75a721133c5e0` |
| `cldr-localenames-full/main/ar/territories.json` | `b78c4a11a9ad8358048998bcda2eb49e205d5ab281f85991ed097af7b972c3d7` |
| `cldr-localenames-full/main/bn/territories.json` | `2b9fb912b70d5f18f339331bea80ff2d4946b49754de5fe35ffba853c66ba332` |
| `cldr-localenames-full/main/ca/territories.json` | `aaa3e2db79b5b8f3c5b5c4eb79b4245c47f9ab7d85852aacd44949a478260b0d` |
| `cldr-localenames-full/main/cs/territories.json` | `8e35c020f86ffd5b9532ad36ef1bc04d73744c85471a70449df666795eadb147` |
| `cldr-localenames-full/main/da/territories.json` | `d6762b0bed0362ff76a3ad52296e51c71ba6ed40113af7b7fc2c0cabb1d68292` |
| `cldr-localenames-full/main/de/territories.json` | `e5b7a831cd70afeaad10a56360c08e2d970e9fe79f254ee8d937a7dfa13686b7` |
| `cldr-localenames-full/main/el/territories.json` | `489974d90d8ccc4647b267467e70cbe9abad3c5995e878a6238a853a3315975c` |
| `cldr-localenames-full/main/fa/territories.json` | `e3ec519abdcbb98b7917a49e99c0cbc5c45816bce0bcf27dc18854867dcac1bb` |
| `cldr-localenames-full/main/fi/territories.json` | `81859ed7a33ff9ad9f770d8843b665c148845e8098121b33442f1470b84f9159` |
| `cldr-localenames-full/main/he/territories.json` | `f55a252b9b47cf57312e42dee1ceecddf4a5758d43672c62a57900b5405f62a7` |
| `cldr-localenames-full/main/hi/territories.json` | `f77f9c0c4f8bb7062dfe40edca416beae34e17b89714dabedca2f2b41ed77121` |
| `cldr-localenames-full/main/hu/territories.json` | `2315359c90f44c5de51d5466bf70b4b4914924cb4bdbef80d8650f9da071184c` |
| `cldr-localenames-full/main/id/territories.json` | `3cf194baf7eb6513ddddb025d7116e34a0d31f4e22408aa0b3133d731c15ff23` |
| `cldr-localenames-full/main/it/territories.json` | `d41462485baabf9b0b70de0092a173a45a7af8c415ace686e6cbe1909baf390f` |
| `cldr-localenames-full/main/ko/territories.json` | `47b2f98d9cbf823068b0594074fe5db7fde80f9baf6a8038bd24ed81aefe7829` |
| `cldr-localenames-full/main/ms/territories.json` | `6e7b64f79d1a2573a63066e2b5aca9167d80134145b3eea9f3fb960bc3ceabc1` |
| `cldr-localenames-full/main/nb/territories.json` | `4f0634fb6ae7b6717313fdde40f84b4df677f98987652497ad4e19298c5b76ee` |
| `cldr-localenames-full/main/nl/territories.json` | `51f5d8ffc56cee8b610b2857eb491d151ad2866da49eccbd7b9ff0d6461f9b3c` |
| `cldr-localenames-full/main/pl/territories.json` | `ae91e6cb2c761bc158f08ae3bf9a6d495b05914ac945cc6eea1bee2b8b532aab` |
| `cldr-localenames-full/main/ro/territories.json` | `eb7343d8858c2888cc56b076c216e1bbee84ce4efcccc0d41308c62a0a56664a` |
| `cldr-localenames-full/main/ru/territories.json` | `305ba1f9eecb1b0151ab081a111aaa8a5898d38c9d57bfbfa125734e508a2389` |
| `cldr-localenames-full/main/sv/territories.json` | `8f11c17116f5740ca6f0ccbe404542b65c678033594d1f0f027942131bd981cd` |
| `cldr-localenames-full/main/th/territories.json` | `e4c6fd21ec75686f51e9bf986856cac2d6a4cddefe9065373282a7510bcefcd0` |
| `cldr-localenames-full/main/tr/territories.json` | `4b9b52e756c79f8b4c81e7c2c5bd2c2ba9338f0c80f2dceeee53ba4561d872b5` |
| `cldr-localenames-full/main/uk/territories.json` | `42728ca8f926c33c1efb6b4f4c30e09c17f9628d370912c96e96c28334e82b7d` |
| `cldr-localenames-full/main/vi/territories.json` | `1bf0ad4f7286b12b326f9d4387af6d4bcc4e1099a269c2ec9a6c9e5d6db20476` |
| `cldr-subdivisions-full/subdivisions/en/en.json` | `5e0245bee8bc8b845ddc6c9f7e03f21ddd9d9c486326a90372fd99a8a76268b2` |
| `LICENSE` (the repository's) | `220ba0e1c43b99530d2d5bdb892a99dca0989414f51ab695ecd90163eaa1ec3b` |

## The IANA time zone database, release 2026f

- **Licence:** public domain.
- **Gives:** the list of ISO 3166-1 countries, a second English name where it differs from CLDR's, and each country's
  time zones, all of them in `time_zones`. A country with one zone gets it as `time_zone`.
- A country with several gets a `time_zone` only where CLDR names one. That is either the zone `primaryZones.json`
  gives (Germany: `Europe/Berlin`), or, when all its zones keep one metazone's time today, the zone `metaZones.json`
  maps that metazone to for the country, or for the world if that zone is the country's (Argentina:
  `America/Argentina/Buenos_Aires`). Otherwise it gets none (the United States, Brazil, Russia…): a guess would be
  worse than no answer.
- CLDR names some zones by an older ID (`Europe/Kiev`). The builder takes the `zone.tab` zone whose compiled file in
  the zoneinfo folder has the same bytes (tzdata links the two). It takes one match or none.

| File read | SHA-256 |
|---|---|
| `iso3166.tab` | `837c80785080c8433fd9d4ea87e78f161ac7a40389301c5153d4f90198baeb2a` |
| `zone.tab` | `e2e8e31c4e10f44576c79345e76060591dbb3eef6ce14e006afc8a373caa9593` |

## What is in the pack

- A country is a territory of ISO 3166-1 that M49 places, plus Kosovo as `XK` (CLDR's code, used by most data).
  Groupings such as the European Union are not countries.
- A subdivision's code is ISO 3166-2's (`BR-SP`), from CLDR's (`brsp`).
- The names of the 26 more languages go in `aliases`. A name is left out when it is a shown name (one of the six
  languages', or another English one) of another country, so it never hides that country. A two- or three-letter
  Latin short form (Romanian's `RU` for the United Kingdom) is left out too, since it reads as a code. A name two
  countries share in those languages (`Kongo`) is in both, and so finds neither.

## Natural Earth: the map's areas

- **Licence:** public domain. Natural Earth asks for no credit; <https://www.naturalearthdata.com>.
- **Read:** 2026-12-26, from the GeoJSON of <https://github.com/nvkelso/natural-earth-vector>.
- **Gives:** the borders and names of `boundaries.txt`: the world and the continents by country, each country by its
  states or provinces, and some countries by their larger regions. Borders are as that data draws them, simplified for
  a card. The large lakes are cut out, so that a map does not show them as land.
- **Built by:** `cargo run --release -p cobolt-insight --example build_boundaries -- <folder with both> <this folder>`,
  after the two CSV files, whose country names it takes.

| File read | SHA-256 |
|---|---|
| `ne_50m_admin_0_countries_lakes.geojson` | `b4c14911c7eec4a5d920b90294de6c16fdb078425b2caa6974a38a0b261f9667` |
| `ne_10m_admin_1_states_provinces_lakes.geojson` | `ff5e330cf097a639cc413ab849814d605ba76307235e3a9eba5d1aa0491beba1` |

## Natural Earth: where a point is

- **Licence, origin and date:** as above.
- **Gives:** the outlines of `places.txt`, in degrees, on a grid of 1/200 of a degree. A line may move by two steps of
  it, about a kilometer. The lakes stay in, so that a ship on one is in its state.
- **Whose a place is:** as ISO 3166 says, not as Natural Earth draws who holds it. Crimea and Sevastopol are Ukraine's
  (`UA-43`, `UA-40`), and French Guiana, Puerto Rico or Bonaire have their own country codes. A place ISO 3166 gives
  to nobody (Northern Cyprus, Somaliland, the Siachen Glacier) finds nothing.
- **Which subdivision:** the region's ISO 3166-2 code, when the pack has it and the two names agree. Where the code
  has changed since, the subdivision of the same name, or the builder's own short list. Otherwise only the country is
  known: 262 of the 4,596 regions, most of them territories without subdivisions.
- **Built by:** `cargo run --release -p cobolt-insight --example build_places -- <folder with it> <this folder>`, after
  the two CSV files. It prints every region without a subdivision and every one found by its name.

| File read | SHA-256 |
|---|---|
| `ne_10m_admin_1_states_provinces.geojson` | `22d0e3ad85eb3e27f17cabf8ba2d50e554fbc27a87796ff891d958185da62fb5` |
