"""Deterministic offer checks against independently captured business records."""

from fractions import Fraction

from omnicaliber_worker import Facts, Rule, Scalars, Worker

OFFER = Scalars(
    {
        "sku": "$.sku",
        "currency": "$.currency",
        "date": "$.effective_on",
        "price": "$.unit_price",
    }
)


def reference(role: str, fields: dict[str, str]) -> Scalars:
    return Scalars(
        {
            "sku": "$.sku",
            "currency": "$.currency",
            "from": "$.valid_from",
            "until": "$.valid_until",
            **fields,
        },
        source=role,
    )


def price_inputs(_options: dict) -> dict[str, Scalars]:
    return {
        "offer": OFFER,
        "catalog": reference("catalog", {"floor": "$.minimum_price"}),
    }


def margin_inputs(_options: dict) -> dict[str, Scalars]:
    return {
        "offer": OFFER,
        "costs": reference("costs", {"cost": "$.unit_cost", "fee": "$.fee_rate"}),
    }


def validate_reference(facts: Facts, role: str) -> bool:
    """Do not compare amounts for another product, currency, or effective period."""
    suitable = True
    for key in ("sku", "currency"):
        offer, approved = facts.field("offer", key), facts.field(role, key)
        if offer.text() != approved.text():
            suitable = False
            facts.results.add(
                facts.finding(f"{role}: {key} differs from offer", offer, approved)
            )
    effective = facts.field("offer", "date")
    start, end = facts.field(role, "from"), facts.field(role, "until")
    first, last = start.date(), end.date()
    if first > last:
        raise ValueError(f"{role}: invalid effective period")
    if not first <= effective.date() <= last:
        suitable = False
        facts.results.add(
            facts.finding(
                f"{role}: record is not effective on offer date", effective, start, end
            )
        )
    return suitable


def price_floor(facts: Facts, _options: dict) -> None:
    if not validate_reference(facts, "catalog"):
        return
    price, floor = facts.field("offer", "price"), facts.field("catalog", "floor")
    amount, minimum = Fraction(price.decimal()), Fraction(floor.decimal())
    if amount <= 0 or minimum < 0:
        raise ValueError("offer price must be positive and catalog floor nonnegative")
    if amount < minimum:
        facts.results.add(
            facts.finding("offer price is below approved catalog floor", price, floor)
        )


def margin_floor(facts: Facts, options: dict) -> None:
    if not validate_reference(facts, "costs"):
        return
    price = facts.field("offer", "price")
    cost, fee = facts.field("costs", "cost"), facts.field("costs", "fee")
    amount, expense, rate = (Fraction(field.decimal()) for field in (price, cost, fee))
    minimum = Fraction(options["minimum_margin"])
    if amount <= 0 or expense < 0 or not 0 <= rate <= 1 or not 0 <= minimum <= 1:
        raise ValueError("invalid price, cost, fee rate, or minimum margin")
    # Cross-multiplication keeps the threshold exact, including repeating ratios.
    if amount - expense - amount * rate < amount * minimum:
        facts.results.add(
            facts.finding(
                "offer contribution margin is below policy minimum", price, cost, fee
            )
        )


if __name__ == "__main__":
    Worker(
        "multi-artifact",
        "1.0.0",
        {
            "price-floor": Rule(price_inputs, price_floor),
            "margin-floor": Rule(margin_inputs, margin_floor),
        },
    ).serve()
