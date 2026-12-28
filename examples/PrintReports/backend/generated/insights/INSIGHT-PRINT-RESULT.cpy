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
      *> INSIGHT-PRINT-RESULT: what INSIGHT-PRINT wrote, or why it wrote nothing.
       01 INSIGHT-PRINT-RESULT.
          05 IT-STATUS PIC X(2).                *> 00 printed, 20 no rows to split, 90 refused or failed
          05 IT-MESSAGE PIC X(256).             *> why, or what did not print as asked
          05 IT-SHEETS PIC 9(9).
          05 IT-FILES PIC 9(9).
          05 IT-PATH PIC X(256).                *> the file, or the folder of a split
