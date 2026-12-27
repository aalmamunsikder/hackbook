# Take part

## Report how it went on your PC

This is worth more than anything else, because we have few PCs to try. A report about a start that failed is as useful as one that worked.

The easy way is the button **Tell Others How It Went...** in Hackbook. You find it in **Get Help**, at the end of **After Installing**, after a stop when Hackbook has no more changes to try, and on the first page of Hackbook inside macOS.

1. Hackbook shows the lines that would become public: the PC, processor, graphics, macOS, how far it came, and what works.
2. Read them. You can change the name of the PC and a few others.
3. **Open on GitHub...** opens a form in your browser with these lines. Nothing is public until you send it there. You need an account at GitHub, and its name is public too. Or choose **Copy Text** and post it where you like.

Hackbook sends nothing by itself, and it leaves out serial numbers, your name, your files and the log.

Without the button, open an issue with [**Report from a real PC**](https://github.com/aalmamunsikder/hackbook/issues/new?template=real-pc.yml).

**Never post** your `EFI` folder, `config.plist` or a full log. They hold serial numbers. `hackbook-cli read-start-logs` takes serial numbers and hardware addresses out of what it shows, so use its answer. Please read it once before you post it.

## Change the code

1. [Build and test](docs/building.md) shows how to get it running.
2. [How it is built](docs/architecture.md) shows where things are.
3. For a new page or a change of the look, open an issue with a picture of your idea first.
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
