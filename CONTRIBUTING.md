# Contributing to OmniCaliber

Bug reports, feature requests, and pull requests are welcome. Open an issue first
for large changes so we can agree on the approach before you write code. Report a
vulnerability privately, as the [security policy](SECURITY.md) explains.

## Give feedback

Send email to [feedback@omnicaliber.com](mailto:feedback@omnicaliber.com)
or [open a public issue](https://github.com/omnicaliber/omnicaliber/issues/new).
The [feedback guide](docs-site/src/content/docs/how-to/give-feedback.md)
includes an example of a short report.

## Pull requests

Open pull requests against `main`. Maintainers review the change here, then import
it into the development repository, test it, and merge it there. An export brings
the accepted change back to this repository with your authorship intact, and a
maintainer links your pull request to the exported commit and closes it. GitHub
shows such pull requests as closed rather than merged.

Before you open a pull request, run the build and test commands in the
[README](README.md#build-and-test). If you change a rule, also follow the
[rule authoring guide](tools/rule-codegen/README.md).

## Sign your commits

This project uses the [Developer Certificate of Origin](https://developercertificate.org/)
(DCO) version 1.1. By signing off a commit, you certify that you wrote the change
or otherwise have the right to submit it under the project's license.

Add a `Signed-off-by` trailer to every commit:

```sh
git commit -s
```

Git adds a line built from your configured name and email:

```text
Signed-off-by: Your Name <you@example.com>
```

The sign-off email must match the commit's author email. CI rejects pull requests
that contain a commit without a matching sign-off. To sign off commits you have
already made on your branch, fetch this repository's `main` and rebase onto it.
Replace `upstream` with your name for the remote that points at this repository:

```sh
git fetch upstream
git rebase --signoff upstream/main
git push --force-with-lease
```

## License

OmniCaliber is licensed under the [Apache License, Version 2.0](LICENSE).
Contributions are accepted under the same license.
