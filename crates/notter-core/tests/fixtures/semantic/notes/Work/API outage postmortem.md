---
id: 01JDQSAMPLE000000000000031
created: 2026-10-03T09:00:00Z
updated: 2026-11-04T18:30:00Z
---
# Incident postmortem: API outage

Impact: API returned errors for 42 minutes on Tuesday, about 30% of requests failed.

Timeline: 14:02 primary database ran out of disk, 14:10 alert fired, 14:25 failover to replica, 14:44 recovered.

Root cause: log table grew without retention. Fixes: retention job, disk usage alert at 80%, practice failovers monthly.
