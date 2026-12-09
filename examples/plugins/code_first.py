"""Business checks composed as Python functions over shared host facts."""

from fractions import Fraction

from omnicaliber_worker import Facts, Rule, Scalars, Worker


def deployment_inputs(options: dict) -> dict[str, Scalars]:
    inputs = {
        "release": Scalars({"build": "$.release.build", "date": "$.release.deploy_on"})
    }
    for environment in options["environments"]:
        prefix = f"$.environments.{environment}"
        inputs[environment] = Scalars(
            {
                "build": f"{prefix}.tested_build",
                "approved": f"{prefix}.approved",
                "expires": f"{prefix}.approval_expires",
            }
        )
    return inputs


def tested_build(facts: Facts, options: dict) -> None:
    release = facts.field("release", "build")
    build = release.text()
    for environment in options["environments"]:
        with facts.results.independent(environment, catch=(ValueError,)):
            tested = facts.field(environment, "build")
            if tested.text() != build:
                facts.results.add(
                    facts.finding(
                        f"{environment}: tests cover a different build "
                        "from this release.",
                        tested,
                        release,
                    )
                )


def deployment_approval(facts: Facts, options: dict) -> None:
    deployment = facts.field("release", "date")
    deploy_on = deployment.date()
    for environment in options["environments"]:
        with facts.results.independent(environment, catch=(ValueError,)):
            approval = facts.field(environment, "approved")
            expiry = facts.field(environment, "expires")
            approved, expires = approval.boolean(), expiry.date()
            if not approved or expires < deploy_on:
                facts.results.add(
                    facts.finding(
                        f"{environment}: approval must cover the deployment date.",
                        approval,
                        expiry,
                        deployment,
                    )
                )


def market_inputs(options: dict) -> dict[str, Scalars]:
    return {
        market: Scalars(
            {
                field: f"$.markets.{market}.{field}"
                for field in ("price", "unit_cost", "fulfillment", "fee_rate")
            }
        )
        for market in options["markets"]
    }


def margin_floor(facts: Facts, options: dict) -> None:
    for market, limits in options["markets"].items():
        with facts.results.independent(market, catch=(ValueError, ArithmeticError)):
            fields = tuple(
                facts.field(market, name)
                for name in ("price", "unit_cost", "fulfillment", "fee_rate")
            )
            price, cost, shipping, fee = (Fraction(field.decimal()) for field in fields)
            if price <= 0 or cost < 0 or shipping < 0 or not 0 <= fee <= 1:
                raise ValueError("invalid price, cost, or fee rate")
            # Fractions preserve exact decimal inputs through the threshold comparison.
            if price * (1 - fee) - cost - shipping < price * Fraction(
                limits["minimum_margin"]
            ):
                facts.results.add(
                    facts.finding(
                        f"{market}: fees and fulfillment leave insufficient margin.",
                        *fields,
                    )
                )


def fee_ceiling(facts: Facts, options: dict) -> None:
    for market, limits in options["markets"].items():
        with facts.results.independent(market, catch=(ValueError, ArithmeticError)):
            fee = facts.field(market, "fee_rate")
            rate = Fraction(fee.decimal())
            if not 0 <= rate <= 1:
                raise ValueError("invalid fee rate")
            if rate > Fraction(limits["maximum_fee"]):
                facts.results.add(
                    facts.finding(
                        f"{market}: marketplace fee exceeds the negotiated ceiling.",
                        fee,
                    )
                )


def supplier_inputs(options: dict) -> dict[str, Scalars]:
    inputs = {"order": Scalars({"delivery": "$.order.delivery_on"})}
    for supplier in options["suppliers"]:
        inputs[supplier] = Scalars(
            {
                field: f"$.suppliers.{supplier}.{field}"
                for field in (
                    "insured_until",
                    "coverage",
                    "audit_passed",
                    "audit_expires",
                )
            }
        )
    return inputs


def supplier_insurance(facts: Facts, options: dict) -> None:
    delivery = facts.field("order", "delivery")
    deliver_on = delivery.date()
    for supplier, minimum in options["suppliers"].items():
        with facts.results.independent(supplier, catch=(ValueError, ArithmeticError)):
            expiry = facts.field(supplier, "insured_until")
            coverage = facts.field(supplier, "coverage")
            expires, amount = (
                expiry.date(),
                Fraction(coverage.decimal()),
            )
            if amount < 0:
                raise ValueError("insurance coverage cannot be negative")
            if expires < deliver_on or amount < Fraction(minimum):
                facts.results.add(
                    facts.finding(
                        f"{supplier}: insurance must cover delivery and exposure.",
                        expiry,
                        coverage,
                        delivery,
                    )
                )


def supplier_audit(facts: Facts, options: dict) -> None:
    delivery = facts.field("order", "delivery")
    deliver_on = delivery.date()
    for supplier in options["suppliers"]:
        with facts.results.independent(supplier, catch=(ValueError,)):
            audit = facts.field(supplier, "audit_passed")
            expiry = facts.field(supplier, "audit_expires")
            passed, expires = audit.boolean(), expiry.date()
            if not passed or expires < deliver_on:
                facts.results.add(
                    facts.finding(
                        f"{supplier}: a passing audit must remain valid "
                        "through delivery.",
                        audit,
                        expiry,
                        delivery,
                    )
                )


WORKER = Worker(
    "code-first",
    "1.0.0",
    {
        "tested-build": Rule(deployment_inputs, tested_build),
        "deployment-approval": Rule(deployment_inputs, deployment_approval),
        "margin-floor": Rule(market_inputs, margin_floor),
        "fee-ceiling": Rule(market_inputs, fee_ceiling),
        "supplier-insurance": Rule(supplier_inputs, supplier_insurance),
        "supplier-audit": Rule(supplier_inputs, supplier_audit),
    },
)

if __name__ == "__main__":
    WORKER.serve()
