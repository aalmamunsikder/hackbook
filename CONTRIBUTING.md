# Take part

## Report how it went on your PC

This is worth more than anything else, because we have few PCs to try. Open an issue with **Report from a real PC**. A report about a start that failed is as useful as one that worked.

**Never post** your `EFI` folder, `config.plist` or a full log. They hold serial numbers. `hackbook-cli read-start-logs` takes serial numbers and hardware addresses out of what it shows, so use its answer. Please read it once before you post it.

## Change the code

1. [Build and test](docs/building.md) shows how to get it running.
2. [How it is built](docs/architecture.md) shows where things are.
3. For a new page or a change of the look, start with the design in `design/hackbook.figcraft`.
4. Run the tests of what you changed, and add one that fails without your change.

### What we hold to

- **For people without technical knowledge.** Say what happens and what to do. No jargon in the window.
- **Not known is not no.** If the app can't tell, it says so. It never guesses, and never calls something tested that nobody tested.
- **No surprise.** Nothing is erased or saved without a clear yes, and there is always a way back.
- **Rules have a source.** A new hardware rule names where it comes from.
- **Private stays private.** No serial numbers, addresses, user names or paths in logs, errors or tests.
- **Drivers come from their authors.** A download has a fixed address and a checksum in the catalogue.
- **Our own code.** Don't copy from projects whose licence doesn't fit BSD 3-Clause.

The compiler's warnings count as errors in the engine.

## Report a security problem

See [SECURITY.md](SECURITY.md).
