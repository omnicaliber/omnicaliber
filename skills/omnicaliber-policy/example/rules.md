# Rule notes

| Qualified ID                  | Authority                                   | Regression test                |
| ----------------------------- | ------------------------------------------- | ------------------------------ |
| `omnicaliber/preferred-terms` | [Billing records](guide.md#billing-records) | [test_billing](test_policy.py) |
| `warehouse/bin-check`         | [Bin digits](guide.md#bin-digits)           | [test_bins](test_policy.py)    |

Keep this map beside the [configuration](omnicaliber.json). If two rules
enforce different parts of one clause, link both rows to the same heading
and state which part each covers.
