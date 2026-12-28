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
      *> DS-CONSULT: the data program of the indexed data source CONSULT, over the file DS-CONSULT-FILE its .cidx describes
      *> (spec 117 §7.3). Only the fields below become PartiQL text; every value is a parameter.
       IDENTIFICATION DIVISION.
       PROGRAM-ID. DS-CONSULT.
       ENVIRONMENT DIVISION.
       INPUT-OUTPUT SECTION.
       FILE-CONTROL.
           SELECT DS-CONSULT-FILE ASSIGN TO "data/consult.dat"
               ORGANIZATION IS INDEXED
               ACCESS MODE IS DYNAMIC
               RECORD KEY IS CO-LINE-ID
               FILE STATUS IS WS-FS
               STORAGE MODE IS MEMORY WITH PERSISTENCE.
       DATA DIVISION.
       FILE SECTION.
      *> Invented data for the print reports.
       FD  DS-CONSULT-FILE
           RECORD CONTAINS 329 CHARACTERS.
           01 CO-RECORD.
               05 CO-LINE-ID PIC X(6).
               05 CO-INVOICE PIC X(8).
               05 CO-ISSUED PIC X(10).
               05 CO-DUE PIC X(10).
               05 CO-CLIENT PIC X(30).
               05 CO-CONTACT PIC X(44).
               05 CO-STREET PIC X(34).
               05 CO-CITY PIC X(24).
               05 CO-PROJECT PIC X(34).
               05 CO-PERIOD PIC X(16).
               05 CO-ORDER-REF PIC X(10).
               05 CO-STEP PIC 9(2).
               05 CO-PHASE PIC X(22).
               05 CO-LINE-NO PIC 9(2).
               05 CO-WORK PIC X(40).
               05 CO-CONSULTANT PIC X(16).
               05 CO-UNIT PIC X(6).
               05 CO-QUANTITY PIC 9(4).
               05 CO-RATE PIC S9(7)V99 USAGE IS COMP-3.
               05 CO-AMOUNT PIC S9(9)V99 USAGE IS COMP-3.
       WORKING-STORAGE SECTION.
       01 WS-FS PIC X(2).
       01 WS-OPENED PIC X(1).
       01 WS-PQ PIC X(16000).
       01 WS-PQ-PTR PIC 9(9).
       01 WS-PQ-STATUS PIC X(2).
       01 WS-PQ-COUNT PIC 9(9).
       01 WS-PQ-ERROR PIC X(512).
       01 WS-PARAMETERS.
           05 WS-P PIC X(256) OCCURS 16 TIMES.
       01 WS-PARAMS PIC 9(3).
       01 WS-WHERE PIC X(1).
       01 WS-LIMITED PIC X(1).
       01 WS-FETCHED PIC X(65536).
       01 WS-FETCHED-LEN PIC 9(9).
       01 WS-LO PIC 9(9).
       01 WS-HI PIC 9(9).
       01 WS-MID PIC 9(9).
       01 WS-NAME PIC X(30).
       01 WS-COLUMN PIC X(4000).
       01 WS-TEXT PIC X(1).
       01 WS-ORDINAL PIC 9(3).
       01 WS-F PIC 9(3).
       01 WS-V PIC 9(3).
       01 WS-K PIC 9(5).
       01 WS-N PIC 9(3).
       01 WS-PUSHED PIC 9(3).
       01 WS-ITEM PIC X(256).
       01 WS-AT PIC 9(9).
       01 WS-HANDED PIC 9(9).
       01 WS-ROW PIC X(131072).
       01 WS-ROW-PTR PIC 9(9).
       01 WS-ROW-USED PIC 9(9) VALUE 0.
       01 WS-ROW-STATUS PIC X(2).
       01 WS-VALUE PIC X(1024).
       01 WS-VALUE-LEN PIC 9(5).
       01 WS-PIECE PIC X(1024).
       01 WS-PIECE-LEN PIC 9(5).
       01 WS-DELIM PIC X(1).
       01 WS-SPECIAL PIC 9(9).
       01 WS-LONG PIC X(1).
       01 WS-DONE PIC X(1).
       LINKAGE SECTION.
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

       PROCEDURE DIVISION USING INSIGHT-REQUEST INSIGHT-RESULT.
       MAIN-PARA.
           MOVE "00" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           MOVE "N" TO IS-PUSHED-DOWN WS-LONG WS-OPENED WS-LIMITED
           MOVE 0 TO WS-HANDED
           PERFORM WRITE-SELECT
           IF IS-STATUS = "00"
               PERFORM WRITE-WHERE
           END-IF
           IF IS-STATUS = "00" AND WS-LONG = "Y"
               MOVE "90" TO IS-STATUS
               MOVE "The statement for the data source CONSULT is longer than 16000 characters; ask for fewer fields or values." TO IS-MESSAGE
           END-IF
           MOVE "N" TO WS-LONG
           IF IS-STATUS = "00"
               PERFORM READ-ROWS
           END-IF
           IF WS-OPENED = "Y"
               CLOSE DS-CONSULT-FILE
           END-IF
           GOBACK.
      *> SELECT <the request's fields, as the record's fields> FROM <the file>.
       WRITE-SELECT.
           MOVE SPACES TO WS-PQ
           MOVE 1 TO WS-PQ-PTR
           STRING "SELECT " DELIMITED BY SIZE
               INTO WS-PQ WITH POINTER WS-PQ-PTR
               ON OVERFLOW MOVE "Y" TO WS-LONG
           END-STRING
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF IS-STATUS = "00"
                   IF WS-F > 1
                       STRING ", " DELIMITED BY SIZE
                           INTO WS-PQ WITH POINTER WS-PQ-PTR
                           ON OVERFLOW MOVE "Y" TO WS-LONG
                       END-STRING
                   END-IF
                   STRING FUNCTION TRIM (WS-COLUMN) DELIMITED BY SIZE
                       INTO WS-PQ WITH POINTER WS-PQ-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               END-IF
           END-PERFORM
           STRING " FROM " DELIMITED BY SIZE
               "DS-CONSULT-FILE" DELIMITED BY SIZE
               INTO WS-PQ WITH POINTER WS-PQ-PTR
               ON OVERFLOW MOVE "Y" TO WS-LONG
           END-STRING
           CONTINUE.
      *> The column a logical field reads, whether it is text, and its place; 90 for a field the source does not have.
       FIND-COLUMN.
           MOVE "N" TO WS-TEXT
           MOVE 0 TO WS-ORDINAL
           EVALUATE WS-NAME
               WHEN "line_id"
                   MOVE "CO-LINE-ID" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 1 TO WS-ORDINAL
               WHEN "invoice"
                   MOVE "CO-INVOICE" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 2 TO WS-ORDINAL
               WHEN "issued"
                   MOVE "CO-ISSUED" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 3 TO WS-ORDINAL
               WHEN "due"
                   MOVE "CO-DUE" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 4 TO WS-ORDINAL
               WHEN "client"
                   MOVE "CO-CLIENT" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 5 TO WS-ORDINAL
               WHEN "contact"
                   MOVE "CO-CONTACT" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 6 TO WS-ORDINAL
               WHEN "street"
                   MOVE "CO-STREET" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 7 TO WS-ORDINAL
               WHEN "city"
                   MOVE "CO-CITY" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 8 TO WS-ORDINAL
               WHEN "project"
                   MOVE "CO-PROJECT" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 9 TO WS-ORDINAL
               WHEN "period"
                   MOVE "CO-PERIOD" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 10 TO WS-ORDINAL
               WHEN "order_ref"
                   MOVE "CO-ORDER-REF" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 11 TO WS-ORDINAL
               WHEN "step"
                   MOVE "CO-STEP" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 12 TO WS-ORDINAL
               WHEN "phase"
                   MOVE "CO-PHASE" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 13 TO WS-ORDINAL
               WHEN "line_no"
                   MOVE "CO-LINE-NO" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 14 TO WS-ORDINAL
               WHEN "work"
                   MOVE "CO-WORK" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 15 TO WS-ORDINAL
               WHEN "consultant"
                   MOVE "CO-CONSULTANT" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 16 TO WS-ORDINAL
               WHEN "unit"
                   MOVE "CO-UNIT" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 17 TO WS-ORDINAL
               WHEN "quantity"
                   MOVE "CO-QUANTITY" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 18 TO WS-ORDINAL
               WHEN "rate"
                   MOVE "CO-RATE" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 19 TO WS-ORDINAL
               WHEN "amount"
                   MOVE "CO-AMOUNT" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 20 TO WS-ORDINAL
               WHEN OTHER
                   MOVE "90" TO IS-STATUS
                   MOVE SPACES TO IS-MESSAGE
                   STRING "The data source CONSULT has no field " DELIMITED BY SIZE
                       FUNCTION TRIM (WS-NAME) DELIMITED BY SIZE
                       "." DELIMITED BY SIZE
                       INTO IS-MESSAGE
                   END-STRING
           END-EVALUATE.
      *> EQ and IN filters on text fields, as parameters; with every filter pushed, IR-LIMIT rows at most.
       WRITE-WHERE.
           MOVE 0 TO WS-PARAMS WS-PUSHED
           MOVE "N" TO WS-WHERE
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FILTER-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-F-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF IS-STATUS = "00" AND WS-TEXT = "Y"
                  AND (IR-F-OP (WS-F) = "EQ" OR IR-F-OP (WS-F) = "IN")
                   MOVE 0 TO WS-N
                   INSPECT IR-F-VALUE (WS-F) TALLYING WS-N FOR ALL X"09"
                   ADD 1 TO WS-N
                   IF WS-PARAMS + WS-N NOT > 16
                       PERFORM PUSH-FILTER
                   END-IF
               END-IF
           END-PERFORM
           IF IS-STATUS = "00" AND WS-PUSHED = IR-FILTER-COUNT
               MOVE "Y" TO IS-PUSHED-DOWN
               IF IR-LIMIT > 0
                   MOVE "Y" TO WS-LIMITED
               END-IF
           END-IF.
       PUSH-FILTER.
           IF WS-WHERE = "N"
               STRING " WHERE " DELIMITED BY SIZE
                   INTO WS-PQ WITH POINTER WS-PQ-PTR
                   ON OVERFLOW MOVE "Y" TO WS-LONG
               END-STRING
               MOVE "Y" TO WS-WHERE
           ELSE
               STRING " AND " DELIMITED BY SIZE
                   INTO WS-PQ WITH POINTER WS-PQ-PTR
                   ON OVERFLOW MOVE "Y" TO WS-LONG
               END-STRING
           END-IF
           STRING FUNCTION TRIM (WS-COLUMN) DELIMITED BY SIZE
               " IN (" DELIMITED BY SIZE
               INTO WS-PQ WITH POINTER WS-PQ-PTR
               ON OVERFLOW MOVE "Y" TO WS-LONG
           END-STRING
           MOVE 1 TO WS-AT
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > WS-N
               MOVE SPACES TO WS-ITEM
               UNSTRING IR-F-VALUE (WS-F) DELIMITED BY X"09" INTO WS-ITEM WITH POINTER WS-AT
               END-UNSTRING
               ADD 1 TO WS-PARAMS
               MOVE WS-ITEM TO WS-P (WS-PARAMS)
               IF WS-V > 1
                   STRING ", ?" DELIMITED BY SIZE
                       INTO WS-PQ WITH POINTER WS-PQ-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               ELSE
                   STRING "?" DELIMITED BY SIZE
                       INTO WS-PQ WITH POINTER WS-PQ-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               END-IF
           END-PERFORM
           STRING ")" DELIMITED BY SIZE
               INTO WS-PQ WITH POINTER WS-PQ-PTR
               ON OVERFLOW MOVE "Y" TO WS-LONG
           END-STRING
           ADD 1 TO WS-PUSHED.
      *> Open the file, run the SELECT, and hand each item to the runner.
       READ-ROWS.
           OPEN INPUT DS-CONSULT-FILE
           IF WS-FS NOT = "00"
               PERFORM FILE-FAILED
           ELSE
               MOVE "Y" TO WS-OPENED
               EVALUATE WS-PARAMS
                   WHEN 0
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS )
                   WHEN 1
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) )
                   WHEN 2
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) )
                   WHEN 3
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) )
                   WHEN 4
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) )
                   WHEN 5
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) )
                   WHEN 6
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) )
                   WHEN 7
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) WS-P (7) )
                   WHEN 8
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) WS-P (7) WS-P (8) )
                   WHEN 9
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) WS-P (7) WS-P (8) WS-P (9) )
                   WHEN 10
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) WS-P (7) WS-P (8) WS-P (9) WS-P (10) )
                   WHEN 11
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) WS-P (7) WS-P (8) WS-P (9) WS-P (10) WS-P (11) )
                   WHEN 12
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) WS-P (7) WS-P (8) WS-P (9) WS-P (10) WS-P (11) WS-P (12) )
                   WHEN 13
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) WS-P (7) WS-P (8) WS-P (9) WS-P (10) WS-P (11) WS-P (12) WS-P (13) )
                   WHEN 14
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) WS-P (7) WS-P (8) WS-P (9) WS-P (10) WS-P (11) WS-P (12) WS-P (13) WS-P (14) )
                   WHEN 15
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) WS-P (7) WS-P (8) WS-P (9) WS-P (10) WS-P (11) WS-P (12) WS-P (13) WS-P (14) WS-P (15) )
                   WHEN 16
                       COBOL::"PARTIQL" ( "DS-CONSULT-FILE" WS-PQ WS-PQ-COUNT WS-PQ-STATUS WS-P (1) WS-P (2) WS-P (3) WS-P (4) WS-P (5) WS-P (6) WS-P (7) WS-P (8) WS-P (9) WS-P (10) WS-P (11) WS-P (12) WS-P (13) WS-P (14) WS-P (15) WS-P (16) )
               END-EVALUATE
               IF WS-PQ-STATUS NOT = "00"
                   MOVE WS-PQ-STATUS TO WS-FS
                   PERFORM FILE-FAILED
               END-IF
           END-IF
           MOVE "N" TO WS-DONE
           IF IS-STATUS NOT = "00"
               MOVE "Y" TO WS-DONE
           END-IF
           PERFORM UNTIL WS-DONE = "Y"
               COBOL::"PARTIQL-FETCH" ( "DS-CONSULT-FILE" WS-FETCHED WS-PQ-STATUS )
               EVALUATE WS-PQ-STATUS
                   WHEN "00"
                       PERFORM HAND-ROW
                   WHEN "10"
                       MOVE "Y" TO WS-DONE
                   WHEN OTHER
                       MOVE WS-PQ-STATUS TO WS-FS
                       PERFORM FILE-FAILED
               END-EVALUATE
               IF IS-STATUS NOT = "00"
                   MOVE "Y" TO WS-DONE
               END-IF
               IF WS-LIMITED = "Y" AND WS-HANDED NOT < IR-LIMIT
                   MOVE "Y" TO WS-DONE
               END-IF
           END-PERFORM.
      *> One item: its values are already separated by tabs; a line break, carriage return or backslash is escaped.
       HAND-ROW.
           MOVE 0 TO WS-SPECIAL
           INSPECT WS-FETCHED TALLYING WS-SPECIAL FOR ALL X"0A" ALL X"0D" ALL "\"
           IF WS-SPECIAL = 0
               COBOL::"INSIGHT-ROW" ( IS-BATCH-HANDLE WS-FETCHED WS-ROW-STATUS )
               PERFORM ROW-SENT
           ELSE
               PERFORM CLEAR-ROW
               PERFORM FETCHED-LENGTH
               PERFORM ESCAPE-ROW
               PERFORM SEND-ROW
           END-IF.
      *> The item's length without its padding: the shortest prefix after which only spaces follow, found by halving.
       FETCHED-LENGTH.
           MOVE 0 TO WS-LO
           MOVE 65536 TO WS-HI
           PERFORM UNTIL WS-LO NOT < WS-HI
               COMPUTE WS-MID = (WS-LO + WS-HI) / 2
               IF WS-FETCHED (WS-MID + 1:65536 - WS-MID) = SPACES
                   MOVE WS-MID TO WS-HI
               ELSE
                   COMPUTE WS-LO = WS-MID + 1
               END-IF
           END-PERFORM
           MOVE WS-LO TO WS-FETCHED-LEN.
       ESCAPE-ROW.
           MOVE 1 TO WS-AT
           PERFORM UNTIL WS-AT > WS-FETCHED-LEN OR WS-LONG = "Y"
               MOVE SPACE TO WS-DELIM
               MOVE 0 TO WS-PIECE-LEN
               UNSTRING WS-FETCHED (1:WS-FETCHED-LEN) DELIMITED BY X"0A" OR X"0D" OR "\"
                   INTO WS-PIECE DELIMITER IN WS-DELIM COUNT IN WS-PIECE-LEN
                   WITH POINTER WS-AT
               END-UNSTRING
               IF WS-PIECE-LEN > 0
                   STRING WS-PIECE (1:WS-PIECE-LEN) DELIMITED BY SIZE
                       INTO WS-ROW WITH POINTER WS-ROW-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               END-IF
               EVALUATE WS-DELIM
                   WHEN X"0A"
                       STRING "\n" DELIMITED BY SIZE
                           INTO WS-ROW WITH POINTER WS-ROW-PTR
                           ON OVERFLOW MOVE "Y" TO WS-LONG
                       END-STRING
                   WHEN X"0D"
                       STRING "\r" DELIMITED BY SIZE
                           INTO WS-ROW WITH POINTER WS-ROW-PTR
                           ON OVERFLOW MOVE "Y" TO WS-LONG
                       END-STRING
                   WHEN "\"
                       STRING "\\" DELIMITED BY SIZE
                           INTO WS-ROW WITH POINTER WS-ROW-PTR
                           ON OVERFLOW MOVE "Y" TO WS-LONG
                       END-STRING
               END-EVALUATE
           END-PERFORM.
       SEND-ROW.
           COMPUTE WS-ROW-USED = WS-ROW-PTR - 1
           IF WS-LONG = "Y"
               MOVE 131072 TO WS-ROW-USED
               MOVE "90" TO IS-STATUS
               MOVE "A row of the data source CONSULT is longer than the 131072 bytes a data program hands back; ask for fewer fields." TO IS-MESSAGE
           ELSE
               COBOL::"INSIGHT-ROW" ( IS-BATCH-HANDLE WS-ROW WS-ROW-STATUS )
               PERFORM ROW-SENT
           END-IF.
       ROW-SENT.
           IF WS-ROW-STATUS NOT = "00"
               MOVE "90" TO IS-STATUS
               MOVE "The Backend refused a row of the data source CONSULT: more rows than one call takes, or a handle that is not this call's." TO IS-MESSAGE
           ELSE
               ADD 1 TO WS-HANDED
           END-IF.
       CLEAR-ROW.
           IF WS-ROW-USED > 0
               MOVE SPACES TO WS-ROW (1:WS-ROW-USED)
           END-IF
           MOVE 1 TO WS-ROW-PTR.
      *> 90 in the source's words; PartiQL's own text, which names the file's fields, only to DISPLAY.
       FILE-FAILED.
           MOVE "90" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           STRING "The data source CONSULT could not be read (file status " DELIMITED BY SIZE
               WS-FS DELIMITED BY SIZE
               ")." DELIMITED BY SIZE
               INTO IS-MESSAGE
           END-STRING
           MOVE SPACES TO WS-PQ-ERROR
           IF WS-OPENED = "Y"
               COBOL::"PARTIQL-ERROR" ( "DS-CONSULT-FILE" WS-PQ-ERROR )
           END-IF
           DISPLAY "DS-CONSULT: file status " WS-FS " " FUNCTION TRIM (WS-PQ-ERROR).
