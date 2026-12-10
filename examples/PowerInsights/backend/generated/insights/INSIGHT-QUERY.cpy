      *> ───────────────────────────────────────────────────────────
      *>  This code was generated automatically by PowerRustCOBOL RAD.
      *>
      *>  DO NOT MODIFY IT DIRECTLY: it is regenerated on every Build,
      *>  Run and Check of the project, so manual edits are lost. It
      *>  is the Visual Insights data contract; change the project's
      *>  data sources and semantic model instead.
      *>
      *>  PowerRustCOBOL and its components are distributed under the
      *>  Apache 2.0 License.
      *> ───────────────────────────────────────────────────────────
      *> INSIGHT-QUERY (contract 2): the SELECT a page sends, over logical tables.
       01 INSIGHT-QUERY.
          05 IQ-CONTRACT PIC 9(3).              *> 2
          05 IQ-INSIGHT PIC X(64).              *> the insight's id
          05 IQ-VERSION PIC X(16).              *> draft or the version number
          05 IQ-PAGE PIC X(64).                 *> the page's id
          05 IQ-VISUAL PIC X(64).               *> the visual's id, or the paper row source
          05 IQ-LANG PIC X(8).                  *> SQL or PARTIQL
          05 IQ-TEXT-LEN PIC 9(6).              *> the length of IQ-TEXT in use
          05 IQ-TEXT PIC X(16000).              *> the SELECT
