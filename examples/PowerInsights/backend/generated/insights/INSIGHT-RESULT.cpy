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
      *> INSIGHT-RESULT: a data program's answer.
       01 INSIGHT-RESULT.
          05 IS-STATUS PIC X(2).                *> 00 ok, 10 partial, 90 error
          05 IS-MESSAGE PIC X(256).
          05 IS-PUSHED-DOWN PIC X(1).           *> Y = filters were applied at the source
          05 IS-BATCH-HANDLE PIC 9(9).          *> INSIGHT-ROW's handle; \N is NULL
