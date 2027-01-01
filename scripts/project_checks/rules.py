"""Register the project checks with the Python worker."""

from omnicaliber_worker import DocumentRule, InputRule, Worker
from project_checks.cli_design import design
from project_checks.cli_examples import examples
from project_checks.configuration import configuration
from project_checks.fragments import fragments
from project_checks.navigation import navigation
from project_checks.option_reference import reference
from project_checks.tutorial_outcome import tutorial

if __name__ == "__main__":
    Worker(
        "project-checks",
        "1.0.0",
        {
            "configuration": DocumentRule(configuration),
            "navigation": DocumentRule(navigation),
            "fragments": DocumentRule(fragments),
            "tutorial-outcome": InputRule(tutorial),
            "cli-examples": DocumentRule(examples),
            "cli-design": DocumentRule(design),
            "option-reference": DocumentRule(reference),
        },
    ).serve()
