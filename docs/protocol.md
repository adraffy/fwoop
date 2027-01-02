# Should Fwoop use croc's protocol?

**No.** [croc](https://github.com/schollz/croc) is good at a different job, and it could only replace the part of Fwoop that
already works. It does have one thing Fwoop lacks: it connects computers on different networks without opening a port. If
Fwoop needs that, [iroh](https://github.com/n0-computer/iroh) fits better, as one more way to connect, off by default.

This is from 1 January 2027. It's based on reading the documentation and parts of the source of croc 11.7.5 and iroh 1.7.0.
Neither has been run with Fwoop.

## Why croc doesn't fit

croc is for sending something once, between any two people. One side starts a send and gets a code, and the other side types it
in. Fwoop is for one person's own computers, which are paired once and always listening.

| | croc | Fwoop |
|---|---|---|
| **Trust** | A new code for each transfer | Pair once, then each computer is known by its key |
| **Getting something from the other computer** | Someone has to start a send there first | Paste at any time |
| **If the other computer is away** | Both have to be there, or an encrypted copy is uploaded to a server | It waits on the computer that's sending |
| **Outside servers** | Uses a public relay unless told not to | Never uses any to connect |
| **Made with** | Go. The Mac download is 12 MB, with its updater. | Rust. The core is 2 MB. |

With croc underneath, Fwoop would still need its own:

- pairing, and a list of computers that stays trusted
- helper that's always listening, and a way to tell it a code for each transfer
- messages for the clipboard, peeking, waiting items and **Shell**

So croc would only take over sending the files. There it offers little that's new: both carry on after a dropped connection, and
both skip files that are already there. The cost would be a Go program inside each app, or croc's protocol rewritten in Rust and
kept up to date. Copies of Fwoop that are already out couldn't connect to new ones.

## What croc does better

- **It gets through more networks.** It tries a direct connection through the routers in between, and uses a relay if that
  fails. That should also work on hotel Wi-Fi that keeps devices apart.
- **It uses IPv6.** Fwoop only uses IPv4.
- **It compresses files** when that helps. Fwoop never does.
- **Far more people use it and look at it.** Nobody has independently reviewed Fwoop.

Being widely used hasn't made receiving files easy to get right. From August to September 2026, croc published four
medium-severity advisories, all fixed since. In each one, the sender used a file name or link to get around the receiver's
protections:

- [deleting other files](https://github.com/schollz/croc/security/advisories/GHSA-wmw5-q587-gx56) with a specially named file
- [overwriting other files](https://github.com/schollz/croc/security/advisories/GHSA-m6m7-376m-rr8g) through a link
- [getting past the block on `.ssh`](https://github.com/schollz/croc/security/advisories/GHSA-pcm6-vvg3-3xmh) with capital letters
- [overwriting without asking](https://github.com/schollz/croc/security/advisories/GHSA-x89h-7h96-v88f) with a specially named file

We tried the same four tricks between two copies of Fwoop, and none of them worked. Fwoop never creates links, gives a number to
anything whose name is taken, and keeps its own lists in `~/.fwoop`, away from received files. One related gap is still open. If
things arrive in your home folder, because you chose it or pasted there, a paired computer can add a `.ssh` folder or another
hidden file that you don't have yet. With **Replace Existing Files** on, it can also replace one you have. Downloads, the usual
folder, isn't affected.

## Reaching computers on other networks

### Tailscale: works with Fwoop as it is

Install [Tailscale](https://tailscale.com) on each computer and use its name or address in **Add Address**. Fwoop needs no
changes. It does need an account and another app on every computer. Tailscale's servers introduce the computers and relay what
can't go directly, without being able to read it. Nobody has tested it with Fwoop yet, so that comes first.

### iroh: the one to try if it should be built in

iroh is a Rust library that connects to a computer by its public key, wherever it is. It tries a direct connection and uses a
relay if that fails. It would be a third way to connect, after the local network and an address. Pairing, messages and files
would stay as they are.

What to know before starting:

- **It needs outside servers**, to introduce the computers and to relay what can't go directly. By default, it uses the ones run
  by the company that makes it. All of that can be turned off or pointed at your own relay.
- **A relay can't read anything**, but it sees IP addresses, times and how much is sent.
- **The free relays are [for development and hobby use](https://docs.iroh.computer/iroh-services/relays/public.md)**, with speed
  limits and no promise that they'll be up.
- **Its keys are a different kind.** iroh uses Ed25519 and Fwoop uses X25519, so each computer would need a second key.
- **It's a big addition.** It brings the Tokio async runtime and its own QUIC and TLS, while Fwoop uses plain threads and TCP.

If someone tries it, these should hold:

1. It's off until someone turns it on for a computer, and the app says that it uses outside servers. Until then, Fwoop contacts
   nothing that it doesn't contact now.
2. Fwoop's own encryption runs inside it, so the key from pairing still decides who gets in. iroh's key is only a hint about
   where to look, like an address.
3. Paired computers swap their iroh keys over a connection that's already trusted. Nobody pairs again.
4. The local network still goes first.
5. People can use their own relay.
6. Copies without it still work with copies that have it.

It's worth keeping if it connects two computers on different home networks, and two on Wi-Fi that keeps devices apart, without
making local transfers slower. Measure how much bigger it makes the core.

## When to look at croc again

- Fwoop should send things to other people, who haven't paired. A code for each transfer is right for that.
- Fwoop should work from a browser or a phone without an app. croc has a browser version.
