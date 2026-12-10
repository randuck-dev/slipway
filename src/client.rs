//! The client side of the protocol (spec A-2 … A-4): connect to the local
//! socket (starting `atlas serve` when none answers) or to `ssh <host> atlas
//! connect`, send requests, read responses and events.
