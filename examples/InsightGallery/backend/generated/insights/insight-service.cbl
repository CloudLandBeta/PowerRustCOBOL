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
      *> INSIGHT-SERVICE: answers a Visual Insights page's request for one visual (spec 117 §7.1).
       IDENTIFICATION DIVISION.
       PROGRAM-ID. INSIGHT-SERVICE.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
       01 INSIGHT-REQUEST.
          05 IR-CONTRACT PIC 9(3).              *> 1
          05 IR-SOURCE PIC X(30).               *> the data source's name
          05 IR-FIELD-COUNT PIC 9(3).
          05 IR-FIELD PIC X(30) OCCURS 64 TIMES. *> the logical columns to read
          05 IR-FILTER-COUNT PIC 9(3).
          05 IR-FILTER OCCURS 32 TIMES.
             10 IR-F-FIELD PIC X(30).
             10 IR-F-OP PIC X(4).               *> EQ NE LT LE GT GE IN BTW
             10 IR-F-VALUE PIC X(256).          *> IN: the values separated by X"09"
          05 IR-GROUP-COUNT PIC 9(3).
          05 IR-GROUP PIC X(30) OCCURS 16 TIMES.
          05 IR-LIMIT PIC 9(9).                 *> 0: no limit
          05 IR-USER PIC X(128).                *> for the data program's own checks and audit
       01 INSIGHT-RESULT.
          05 IS-STATUS PIC X(2).                *> 00 ok, 10 partial, 90 error
          05 IS-MESSAGE PIC X(256).
          05 IS-PUSHED-DOWN PIC X(1).           *> Y = filters were applied at the source
          05 IS-BATCH-HANDLE PIC 9(9).          *> INSIGHT-ROW's handle; \N is NULL
       01 WS-HANDLE PIC 9(9).
      *> The statement run: the Backend's own, never in the answer.
       01 WS-STATEMENT PIC X(16000).
       LINKAGE SECTION.
       01 INSIGHT-QUERY.
          05 IQ-CONTRACT PIC 9(3).              *> 3
          05 IQ-INSIGHT PIC X(64).              *> the insight's id
          05 IQ-VERSION PIC X(16).              *> draft or the version number
          05 IQ-PAGE PIC X(64).                 *> the page's id
          05 IQ-VISUAL PIC X(64).               *> the visual's id, or the paper row source
          05 IQ-FILTERS-LEN PIC 9(6).           *> the length of IQ-FILTERS in use
          05 IQ-FILTERS PIC X(16000).           *> the slicers and selections, JSON
       01 INSIGHT-ANSWER.
          05 IA-STATUS PIC X(2).                *> 00 rows, 10 rows left out, 20 no rows, 90 refused or failed
          05 IA-TRUNCATED PIC X(1).             *> Y when rows were left out to fit IA-JSON
          05 IA-MESSAGE PIC X(256).             *> why, or what the service added
          05 IA-JSON-LEN PIC 9(9).              *> the length of IA-JSON in use
          05 IA-JSON PIC X(262144).             *> {"columns":[...],"rows":[[...]]}

       PROCEDURE DIVISION USING INSIGHT-QUERY RETURNING INSIGHT-ANSWER.
       MAIN-PARA.
           INITIALIZE INSIGHT-ANSWER
           MOVE "N" TO IA-TRUNCATED
      *> The visual's statement, built from its version and the page's filters, checked, with the caller's policies;
      *> a refusal is audited by the runtime.
      *> No groups claims: the caller's groups are the roles the Backend resolved from its identity settings.
           COBOL::"INSIGHT-SQL-PARSE" ( INSIGHT-QUERY "." 50000 " " IA-STATUS IA-MESSAGE WS-STATEMENT )
           IF IA-STATUS NOT = "00"
               GOBACK
           END-IF
      *> Each data source's part, to its data program; its rows go to the runner by handle.
           PERFORM NEXT-REQUEST
           PERFORM UNTIL WS-HANDLE = 0
               INITIALIZE INSIGHT-RESULT
               MOVE WS-HANDLE TO IS-BATCH-HANDLE
               EVALUATE IR-SOURCE
                   WHEN "EDVISITS"
                       CALL "DS-EDVISITS" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "ENCOUNTERS"
                       CALL "DS-ENCOUNTERS" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "BUDGET"
                       CALL "DS-BUDGET" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "MARKETS"
                       CALL "DS-MARKETS" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "CASHBOOK"
                       CALL "DS-CASHBOOK" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "RECEIVE"
                       CALL "DS-RECEIVE" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "STAFFING"
                       CALL "DS-STAFFING" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "STOCK"
                       CALL "DS-STOCK" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "SHIPMENT"
                       CALL "DS-SHIPMENT" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "RESULTS"
                       CALL "DS-RESULTS" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "COMPANY-PLACES"
                       CALL "DS-COMPANY-PLACES" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "WORLDSAL"
                       CALL "DS-WORLDSAL" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "PLACES"
                       CALL "DS-PLACES" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "ORDERS"
                       CALL "DS-ORDERS" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN "CONTACTS"
                       CALL "DS-CONTACTS" USING INSIGHT-REQUEST INSIGHT-RESULT
                   WHEN OTHER
                       MOVE "90" TO IA-STATUS
                       MOVE SPACES TO IA-MESSAGE
                       STRING "This Backend has no data program for the data source " DELIMITED BY SIZE
                           FUNCTION TRIM(IR-SOURCE) DELIMITED BY SIZE
                           "; build the project again." DELIMITED BY SIZE
                           INTO IA-MESSAGE
                       GOBACK
               END-EVALUATE
               IF IS-STATUS NOT = "00" AND IS-STATUS NOT = "10"
                   MOVE "90" TO IA-STATUS
                   MOVE SPACES TO IA-MESSAGE
                   STRING "DS-" DELIMITED BY SIZE
                       FUNCTION TRIM(IR-SOURCE) DELIMITED BY SIZE
                       " answered " DELIMITED BY SIZE
                       IS-STATUS DELIMITED BY SIZE
                       ": " DELIMITED BY SIZE
                       FUNCTION TRIM(IS-MESSAGE) DELIMITED BY SIZE
                       INTO IA-MESSAGE
                   GOBACK
               END-IF
               PERFORM NEXT-REQUEST
           END-PERFORM
      *> The rows joined, filtered, grouped, sorted and limited, as JSON that fits IA-JSON.
           COBOL::"INSIGHT-ANSWER" ( IA-STATUS IA-MESSAGE IA-JSON IA-JSON-LEN )
           IF IA-STATUS = "10"
               MOVE "Y" TO IA-TRUNCATED
           END-IF
           GOBACK.
       NEXT-REQUEST.
           COBOL::"INSIGHT-NEXT-REQUEST" ( INSIGHT-REQUEST WS-HANDLE ).
