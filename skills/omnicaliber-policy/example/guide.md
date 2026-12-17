# Operations style guide

## Billing records

Billing calls the document that requests payment an **invoice**. Use "Close
the invoice." Customers who see "Close the ticket" may close a support request
instead. In Support, a **ticket** tracks a request, so "Close the ticket" is
correct. Preserve code identifiers such as `ticket`.

The [billing override](omnicaliber.json) applies `omnicaliber/preferred-terms`
to whole words in the prose of direct Markdown children of `billing/`.
[The billing test](test_policy.py) covers both contexts. Ask an editor about
mixed-context pages. The rule cannot tell what the writer meant.

## Bin digits

A scanner rejects a mistyped warehouse label. For a standalone uppercase
`BIN-abc-d` with decimal digits, use the last digit of the sum of a, b and c
for d. Use `BIN-123-6` in place of `BIN-123-7` after checking the physical bin.
Other label formats need manual review.

[The warehouse override](omnicaliber.json) runs [warehouse/bin-check](bin_check.py)
on prose in `warehouse/*.md`. See [the bin test](test_policy.py).
The digit cannot prove that the bin exists.
