       IDENTIFICATION DIVISION.
       PROGRAM-ID. MAIN.
      *> PowerInsights — the sample data the insight "Sales performance 2026" reads (spec 117).
      *>
      *> Run it once (rcrun run src/main.cbl, from the project folder) to write the two files the
      *> insight reads that are not text:
      *>   - data/ledger.db, the SQLite database of the SQL connection LEDGER: the sales ledger;
      *>   - data/custmast.dat, the indexed customer master (indexed/custmast.cidx).
      *> The targets and the tickets are CSV files in data/, kept as they are.
      *> Running it again writes the same data again.
       ENVIRONMENT DIVISION.
       INPUT-OUTPUT SECTION.
       FILE-CONTROL.
           COPY "COPYBOOKS/custmast.SEL".
       DATA DIVISION.
       FILE SECTION.
           COPY "COPYBOOKS/custmast.FD".
       WORKING-STORAGE SECTION.
           EXEC SQL INCLUDE SQLCA END-EXEC.

       PROCEDURE DIVISION.
       MAIN-PARA.
           PERFORM WRITE-LEDGER
           PERFORM WRITE-CUSTOMERS
           DISPLAY "PowerInsights: the ledger and the customer master are written."
           GOBACK.

      *> The sales ledger: one row per customer and month. Its columns are the database's names; the data source
      *> LEDGER (insights/datasources/LEDGER.cdsrc) maps them to the business names the insight uses.
       WRITE-LEDGER.
           EXEC SQL CONNECT TO 'LEDGER' AS SEED END-EXEC
           EXEC SQL DROP TABLE IF EXISTS ledger END-EXEC
           EXEC SQL CREATE TABLE ledger (cust_id TEXT, period_month TEXT, period_quarter TEXT,
               channel TEXT, revenue NUMERIC, cost NUMERIC, order_count INTEGER) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C01', 'Jan', 'Q1', 'Web', 1000.00, 550.00, 5) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C01', 'Feb', 'Q1', 'Retail', 1120.00, 649.60, 7) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C01', 'Mar', 'Q1', 'Partner', 1240.00, 756.40, 9) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C01', 'Apr', 'Q2', 'Web', 1360.00, 870.40, 11) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C01', 'May', 'Q2', 'Retail', 1480.00, 814.00, 13) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C01', 'Jun', 'Q2', 'Partner', 1600.00, 928.00, 15) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C02', 'Jan', 'Q1', 'Retail', 1250.00, 725.00, 8) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C02', 'Feb', 'Q1', 'Partner', 1407.00, 858.27, 10) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C02', 'Mar', 'Q1', 'Web', 1564.00, 1000.96, 12) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C02', 'Apr', 'Q2', 'Retail', 1721.00, 946.55, 14) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C02', 'May', 'Q2', 'Partner', 1878.00, 1089.24, 5) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C02', 'Jun', 'Q2', 'Web', 2035.00, 1241.35, 7) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C03', 'Jan', 'Q1', 'Partner', 1500.00, 915.00, 11) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C03', 'Feb', 'Q1', 'Web', 1694.00, 1084.16, 13) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C03', 'Mar', 'Q1', 'Retail', 1888.00, 1038.40, 15) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C03', 'Apr', 'Q2', 'Partner', 1882.00, 1091.56, 6) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C03', 'May', 'Q2', 'Web', 2076.00, 1266.36, 8) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C03', 'Jun', 'Q2', 'Retail', 2270.00, 1452.80, 10) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C04', 'Jan', 'Q1', 'Web', 1750.00, 1120.00, 14) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C04', 'Feb', 'Q1', 'Retail', 1981.00, 1089.55, 5) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C04', 'Mar', 'Q1', 'Partner', 2012.00, 1166.96, 7) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C04', 'Apr', 'Q2', 'Web', 2243.00, 1368.23, 9) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C04', 'May', 'Q2', 'Retail', 2274.00, 1455.36, 11) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C04', 'Jun', 'Q2', 'Partner', 2505.00, 1377.75, 13) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C05', 'Jan', 'Q1', 'Retail', 2000.00, 1100.00, 6) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C05', 'Feb', 'Q1', 'Partner', 2268.00, 1315.44, 8) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C05', 'Mar', 'Q1', 'Web', 2336.00, 1424.96, 10) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C05', 'Apr', 'Q2', 'Retail', 2404.00, 1538.56, 12) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C05', 'May', 'Q2', 'Partner', 2672.00, 1469.60, 14) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C05', 'Jun', 'Q2', 'Web', 2740.00, 1589.20, 5) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C06', 'Jan', 'Q1', 'Partner', 2250.00, 1305.00, 9) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C06', 'Feb', 'Q1', 'Web', 2555.00, 1558.55, 11) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C06', 'Mar', 'Q1', 'Retail', 2660.00, 1702.40, 13) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C06', 'Apr', 'Q2', 'Partner', 2765.00, 1520.75, 15) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C06', 'May', 'Q2', 'Web', 2870.00, 1664.60, 6) END-EXEC
           EXEC SQL INSERT INTO ledger VALUES ('C06', 'Jun', 'Q2', 'Retail', 2975.00, 1814.75, 8) END-EXEC
           EXEC SQL COMMIT END-EXEC
           IF SQLSTATE NOT = "00000"
               DISPLAY "PowerInsights: the ledger was not written (SQLSTATE " SQLSTATE ")."
           END-IF
           EXEC SQL DISCONNECT SEED END-EXEC.

      *> The customer master: each customer's region and segment.
       WRITE-CUSTOMERS.
           OPEN OUTPUT CUSTMAST
           MOVE "C01" TO CM-CUST-ID
           MOVE "East" TO CM-REGION
           MOVE "Retail" TO CM-SEGMENT
           MOVE 1250.50 TO CM-BALANCE
           WRITE CM-REC
           MOVE "C02" TO CM-CUST-ID
           MOVE "West" TO CM-REGION
           MOVE "Enterprise" TO CM-SEGMENT
           MOVE 1625.50 TO CM-BALANCE
           WRITE CM-REC
           MOVE "C03" TO CM-CUST-ID
           MOVE "North" TO CM-REGION
           MOVE "SMB" TO CM-SEGMENT
           MOVE 2000.50 TO CM-BALANCE
           WRITE CM-REC
           MOVE "C04" TO CM-CUST-ID
           MOVE "South" TO CM-REGION
           MOVE "Retail" TO CM-SEGMENT
           MOVE 2375.50 TO CM-BALANCE
           WRITE CM-REC
           MOVE "C05" TO CM-CUST-ID
           MOVE "East" TO CM-REGION
           MOVE "Enterprise" TO CM-SEGMENT
           MOVE 2750.50 TO CM-BALANCE
           WRITE CM-REC
           MOVE "C06" TO CM-CUST-ID
           MOVE "West" TO CM-REGION
           MOVE "SMB" TO CM-SEGMENT
           MOVE 3125.50 TO CM-BALANCE
           WRITE CM-REC
           CLOSE CUSTMAST.
