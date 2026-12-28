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
      *> DS-COFFEE-LINES: the data program of the SQL data source COFFEE-LINES, through the project's SQL Connection
      *> REPORTS (spec 117 §7.3). Only the columns below become SQL text; every value is a parameter.
       IDENTIFICATION DIVISION.
       PROGRAM-ID. DS-COFFEE-LINES.
       DATA DIVISION.
       WORKING-STORAGE SECTION.
           EXEC SQL INCLUDE SQLCA END-EXEC.
           EXEC SQL INCLUDE SQLDA END-EXEC.
       01 WS-STMT PIC X(32000).
       01 WS-STMT-PTR PIC 9(9).
       01 WS-NAME PIC X(30).
       01 WS-COLUMN PIC X(4000).
       01 WS-TEXT PIC X(1).
       01 WS-ORDINAL PIC 9(3).
       01 WS-F PIC 9(3).
       01 WS-V PIC 9(3).
       01 WS-N PIC 9(3).
       01 WS-PARAMS PIC 9(3).
       01 WS-PUSHED PIC 9(3).
       01 WS-WHERE PIC X(1).
       01 WS-ITEM PIC X(256).
       01 WS-AT PIC 9(5).
       01 WS-LIMIT PIC Z(8)9.
       01 WS-ROW PIC X(131072).
       01 WS-ROW-PTR PIC 9(9).
       01 WS-ROW-USED PIC 9(9) VALUE 0.
       01 WS-ROW-STATUS PIC X(2).
       01 WS-VALUE PIC X(1024).
       01 WS-VALUE-LEN PIC 9(5).
       01 WS-PIECE PIC X(1024).
       01 WS-PIECE-LEN PIC 9(5).
       01 WS-DELIM PIC X(1).
       01 WS-SPECIAL PIC 9(5).
       01 WS-LONG PIC X(1).
       01 WS-CONNECTED PIC X(1).
       01 WS-OPEN PIC X(1).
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
           MOVE "N" TO IS-PUSHED-DOWN WS-LONG WS-CONNECTED WS-OPEN
           PERFORM WRITE-SELECT
           IF IS-STATUS = "00"
               PERFORM WRITE-WHERE
           END-IF
           IF IS-STATUS = "00" AND WS-LONG = "Y"
               MOVE "90" TO IS-STATUS
               MOVE "The statement for the data source COFFEE-LINES is longer than 32000 characters; ask for fewer fields or values." TO IS-MESSAGE
           END-IF
           IF IS-STATUS = "00"
               PERFORM READ-ROWS
           END-IF
           PERFORM FINISH
           GOBACK.
      *> SELECT <the request's fields, as the source's columns> FROM <the source's table>.
       WRITE-SELECT.
           MOVE SPACES TO WS-STMT
           MOVE 1 TO WS-STMT-PTR
           STRING "SELECT " DELIMITED BY SIZE
               INTO WS-STMT WITH POINTER WS-STMT-PTR
               ON OVERFLOW MOVE "Y" TO WS-LONG
           END-STRING
           PERFORM VARYING WS-F FROM 1 BY 1 UNTIL WS-F > IR-FIELD-COUNT OR IS-STATUS NOT = "00"
               MOVE IR-FIELD (WS-F) TO WS-NAME
               PERFORM FIND-COLUMN
               IF IS-STATUS = "00"
                   IF WS-F > 1
                       STRING ", " DELIMITED BY SIZE
                           INTO WS-STMT WITH POINTER WS-STMT-PTR
                           ON OVERFLOW MOVE "Y" TO WS-LONG
                       END-STRING
                   END-IF
                   STRING FUNCTION TRIM (WS-COLUMN) DELIMITED BY SIZE
                       INTO WS-STMT WITH POINTER WS-STMT-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               END-IF
           END-PERFORM
           STRING " FROM " DELIMITED BY SIZE
               "export_lines" DELIMITED BY SIZE
               INTO WS-STMT WITH POINTER WS-STMT-PTR
               ON OVERFLOW MOVE "Y" TO WS-LONG
           END-STRING
           CONTINUE.
      *> The column a logical field reads, and whether it is text; 90 for a field the source does not have.
       FIND-COLUMN.
           MOVE "N" TO WS-TEXT
           EVALUATE WS-NAME
               WHEN "line_id"
                   MOVE "line_id" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 1 TO WS-ORDINAL
               WHEN "invoice"
                   MOVE "invoice" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 2 TO WS-ORDINAL
               WHEN "issued"
                   MOVE "issued" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 3 TO WS-ORDINAL
               WHEN "due"
                   MOVE "due" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 4 TO WS-ORDINAL
               WHEN "buyer"
                   MOVE "buyer" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 5 TO WS-ORDINAL
               WHEN "street"
                   MOVE "street" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 6 TO WS-ORDINAL
               WHEN "city"
                   MOVE "city" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 7 TO WS-ORDINAL
               WHEN "country"
                   MOVE "country" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 8 TO WS-ORDINAL
               WHEN "terms"
                   MOVE "terms" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 9 TO WS-ORDINAL
               WHEN "vessel"
                   MOVE "vessel" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 10 TO WS-ORDINAL
               WHEN "container"
                   MOVE "container" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 11 TO WS-ORDINAL
               WHEN "port"
                   MOVE "port" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 12 TO WS-ORDINAL
               WHEN "arrives"
                   MOVE "arrives" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 13 TO WS-ORDINAL
               WHEN "step"
                   MOVE "step" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 14 TO WS-ORDINAL
               WHEN "section"
                   MOVE "section" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 15 TO WS-ORDINAL
               WHEN "lot"
                   MOVE "lot" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 16 TO WS-ORDINAL
               WHEN "item"
                   MOVE "item" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 17 TO WS-ORDINAL
               WHEN "origin"
                   MOVE "origin" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 18 TO WS-ORDINAL
               WHEN "cup"
                   MOVE "cup" TO WS-COLUMN
                   MOVE "Y" TO WS-TEXT
                   MOVE 19 TO WS-ORDINAL
               WHEN "bags"
                   MOVE "bags" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 20 TO WS-ORDINAL
               WHEN "net_kg"
                   MOVE "net_kg" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 21 TO WS-ORDINAL
               WHEN "price_kg"
                   MOVE "price_kg" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 22 TO WS-ORDINAL
               WHEN "amount"
                   MOVE "amount" TO WS-COLUMN
                   MOVE "N" TO WS-TEXT
                   MOVE 23 TO WS-ORDINAL
               WHEN OTHER
                   MOVE "90" TO IS-STATUS
                   MOVE SPACES TO IS-MESSAGE
                   STRING "The data source COFFEE-LINES has no field " DELIMITED BY SIZE
                       FUNCTION TRIM (WS-NAME) DELIMITED BY SIZE
                       "." DELIMITED BY SIZE
                       INTO IS-MESSAGE
                   END-STRING
           END-EVALUATE.
      *> EQ and IN filters on text columns, as parameters; a LIMIT only when every filter was pushed.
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
                   IF WS-PARAMS + WS-N NOT > 100
                       PERFORM PUSH-FILTER
                   END-IF
               END-IF
           END-PERFORM
           IF IS-STATUS = "00" AND WS-PUSHED = IR-FILTER-COUNT
               MOVE "Y" TO IS-PUSHED-DOWN
               IF IR-LIMIT > 0
                   MOVE IR-LIMIT TO WS-LIMIT
                   STRING " LIMIT " DELIMITED BY SIZE
                       FUNCTION TRIM (WS-LIMIT) DELIMITED BY SIZE
                       INTO WS-STMT WITH POINTER WS-STMT-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               END-IF
           END-IF.
       PUSH-FILTER.
           IF WS-WHERE = "N"
               STRING " WHERE " DELIMITED BY SIZE
                   INTO WS-STMT WITH POINTER WS-STMT-PTR
                   ON OVERFLOW MOVE "Y" TO WS-LONG
               END-STRING
               MOVE "Y" TO WS-WHERE
           ELSE
               STRING " AND " DELIMITED BY SIZE
                   INTO WS-STMT WITH POINTER WS-STMT-PTR
                   ON OVERFLOW MOVE "Y" TO WS-LONG
               END-STRING
           END-IF
           STRING FUNCTION TRIM (WS-COLUMN) DELIMITED BY SIZE
               " IN (" DELIMITED BY SIZE
               INTO WS-STMT WITH POINTER WS-STMT-PTR
               ON OVERFLOW MOVE "Y" TO WS-LONG
           END-STRING
           MOVE 1 TO WS-AT
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > WS-N
               MOVE SPACES TO WS-ITEM
               UNSTRING IR-F-VALUE (WS-F) DELIMITED BY X"09" INTO WS-ITEM WITH POINTER WS-AT
               END-UNSTRING
               ADD 1 TO WS-PARAMS
               MOVE WS-ITEM TO SQLDA-VALUE (WS-PARAMS)
               MOVE 0 TO SQLDA-IND (WS-PARAMS)
               IF WS-V > 1
                   STRING ", ?" DELIMITED BY SIZE
                       INTO WS-STMT WITH POINTER WS-STMT-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               ELSE
                   STRING "?" DELIMITED BY SIZE
                       INTO WS-STMT WITH POINTER WS-STMT-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               END-IF
           END-PERFORM
           STRING ")" DELIMITED BY SIZE
               INTO WS-STMT WITH POINTER WS-STMT-PTR
               ON OVERFLOW MOVE "Y" TO WS-LONG
           END-STRING
           ADD 1 TO WS-PUSHED.
      *> Connect, prepare, open with the parameters, and hand each row to the runner.
       READ-ROWS.
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > 100
               SET SQLDA-DATA (WS-V) TO NULL
               SET SQLDA-IND-PTR (WS-V) TO NULL
           END-PERFORM
           EXEC SQL CONNECT TO 'REPORTS' AS DS_COFFEE_LINES END-EXEC
           IF SQLSTATE NOT = "00000"
               PERFORM SQL-FAILED
           ELSE
               MOVE "Y" TO WS-CONNECTED
               EXEC SQL PREPARE DSS_COFFEE_LINES FROM :WS-STMT END-EXEC
               IF SQLSTATE NOT = "00000"
                   PERFORM SQL-FAILED
               END-IF
           END-IF
           EXEC SQL DECLARE DSC_COFFEE_LINES CURSOR FOR DSS_COFFEE_LINES END-EXEC
           IF IS-STATUS = "00"
               MOVE WS-PARAMS TO SQLDA-COUNT
               EXEC SQL OPEN DSC_COFFEE_LINES USING DESCRIPTOR SQLDA END-EXEC
               IF SQLSTATE NOT = "00000"
                   PERFORM SQL-FAILED
               ELSE
                   MOVE "Y" TO WS-OPEN
               END-IF
           END-IF
           IF IS-STATUS = "00"
               MOVE IR-FIELD-COUNT TO SQLDA-COUNT
               MOVE "N" TO WS-DONE
               PERFORM UNTIL WS-DONE = "Y"
                   EXEC SQL FETCH DSC_COFFEE_LINES USING DESCRIPTOR SQLDA END-EXEC
                   EVALUATE SQLSTATE
                       WHEN "00000"
                           PERFORM HAND-ROW
                       WHEN "02000"
                           MOVE "Y" TO WS-DONE
                       WHEN "01004"
                           MOVE "90" TO IS-STATUS
                           MOVE "A value of the data source COFFEE-LINES is longer than the 1024 characters a data program reads." TO IS-MESSAGE
                       WHEN OTHER
                           PERFORM SQL-FAILED
                   END-EVALUATE
                   IF IS-STATUS NOT = "00"
                       MOVE "Y" TO WS-DONE
                   END-IF
               END-PERFORM
           END-IF.
      *> One row: its values separated by X"09", NULL as \N, a tab, line break, carriage return or backslash escaped.
       HAND-ROW.
           IF WS-ROW-USED > 0
               MOVE SPACES TO WS-ROW (1:WS-ROW-USED)
           END-IF
           MOVE 1 TO WS-ROW-PTR
           PERFORM VARYING WS-V FROM 1 BY 1 UNTIL WS-V > IR-FIELD-COUNT OR WS-LONG = "Y"
               IF WS-V > 1
                   STRING X"09" DELIMITED BY SIZE
                       INTO WS-ROW WITH POINTER WS-ROW-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               END-IF
               IF SQLDA-IND (WS-V) < 0
                   STRING "\N" DELIMITED BY SIZE
                       INTO WS-ROW WITH POINTER WS-ROW-PTR
                       ON OVERFLOW MOVE "Y" TO WS-LONG
                   END-STRING
               ELSE
                   MOVE SQLDA-VALUE (WS-V) TO WS-VALUE
      *> Its length without the field's trailing spaces (FUNCTION TRIM would take leading ones, tabs and line breaks too).
                   MOVE FUNCTION REVERSE (WS-VALUE) TO WS-PIECE
                   MOVE 0 TO WS-VALUE-LEN
                   INSPECT WS-PIECE TALLYING WS-VALUE-LEN FOR LEADING SPACES
                   COMPUTE WS-VALUE-LEN = 1024 - WS-VALUE-LEN
                   MOVE 0 TO WS-SPECIAL
                   INSPECT WS-VALUE TALLYING WS-SPECIAL FOR ALL X"09" ALL X"0A" ALL X"0D" ALL "\"
                   IF WS-SPECIAL > 0
                       PERFORM ESCAPE-VALUE
                   ELSE
                       IF WS-VALUE-LEN > 0
                           STRING WS-VALUE (1:WS-VALUE-LEN) DELIMITED BY SIZE
                               INTO WS-ROW WITH POINTER WS-ROW-PTR
                               ON OVERFLOW MOVE "Y" TO WS-LONG
                           END-STRING
                       END-IF
                   END-IF
               END-IF
           END-PERFORM
           COMPUTE WS-ROW-USED = WS-ROW-PTR - 1
           IF WS-LONG = "Y"
               MOVE 131072 TO WS-ROW-USED
               MOVE "90" TO IS-STATUS
               MOVE "A row of the data source COFFEE-LINES is longer than the 131072 bytes a data program hands back; ask for fewer fields." TO IS-MESSAGE
           ELSE
               COBOL::"INSIGHT-ROW" ( IS-BATCH-HANDLE WS-ROW WS-ROW-STATUS )
               IF WS-ROW-STATUS NOT = "00"
                   MOVE "90" TO IS-STATUS
                   MOVE "The Backend refused a row of the data source COFFEE-LINES: more rows than one call takes, or a handle that is not this call's." TO IS-MESSAGE
               END-IF
           END-IF.
       ESCAPE-VALUE.
           MOVE 1 TO WS-AT
           PERFORM UNTIL WS-AT > WS-VALUE-LEN OR WS-LONG = "Y"
               MOVE SPACE TO WS-DELIM
               MOVE 0 TO WS-PIECE-LEN
               UNSTRING WS-VALUE (1:WS-VALUE-LEN) DELIMITED BY X"09" OR X"0A" OR X"0D" OR "\"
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
                   WHEN X"09"
                       STRING "\t" DELIMITED BY SIZE
                           INTO WS-ROW WITH POINTER WS-ROW-PTR
                           ON OVERFLOW MOVE "Y" TO WS-LONG
                       END-STRING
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
      *> 90 in the source's words; the database's own message, which may name its tables, only to DISPLAY.
       SQL-FAILED.
           MOVE "90" TO IS-STATUS
           MOVE SPACES TO IS-MESSAGE
           STRING "The data source COFFEE-LINES could not be read (SQLSTATE " DELIMITED BY SIZE
               SQLSTATE DELIMITED BY SIZE
               ")." DELIMITED BY SIZE
               INTO IS-MESSAGE
           END-STRING
           DISPLAY "DS-COFFEE-LINES: SQLSTATE " SQLSTATE " " FUNCTION TRIM (SQLCA-MESSAGE).
      *> The cursor and the connection closed on every path.
       FINISH.
           IF WS-OPEN = "Y"
               EXEC SQL CLOSE DSC_COFFEE_LINES END-EXEC
               MOVE "N" TO WS-OPEN
           END-IF
           IF WS-CONNECTED = "Y"
               EXEC SQL DISCONNECT DS_COFFEE_LINES END-EXEC
               MOVE "N" TO WS-CONNECTED
           END-IF.
