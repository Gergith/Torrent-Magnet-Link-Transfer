use crate::control::{ask, Request, Status};
use crate::Command;
use anyhow::{bail, Context, Result};
use linkrelay_core::{Item, Status as ItemStatus};
use std::path::Path;
use std::time::Duration;

pub async fn run(data: &Path, command: Command) -> Result<()> {
    match command {
        Command::Run(_) => unreachable!("handled in main"),
        Command::Pair => pair(data).await,
        Command::Status => {
            print_status(&ask(data, &Request::Status).await?);
            Ok(())
        }
        Command::List => {
            let status = ask(data, &Request::Status).await?;
            if status.items.is_empty() {
                println!("Nothing has arrived yet.");
            }
            for (n, item) in status.items.iter().enumerate() {
                println!("{:>3}  {:<9} {}", n + 1, word(item), printable(&item.name));
                if let Some(e) = &item.error {
                    println!("     {}", printable(e));
                }
            }
            print_not_taken(&status);
            Ok(())
        }
        Command::Remove { numbers, opened } => {
            let items = ask(data, &Request::Status).await?.items;
            let mut ids = numbers.iter().map(|n| id(&items, *n)).collect::<Result<Vec<_>>>()?;
            if opened {
                ids.extend(items.iter().filter(|i| i.status == ItemStatus::Opened).map(|i| i.id.clone()));
            }
            ids.sort();
            ids.dedup();
            let count = ids.len();
            ask(data, &Request::Remove(ids)).await?;
            println!("Removed {count}. The torrents stay in your torrent app.");
            Ok(())
        }
        Command::Retry { number } => {
            let items = ask(data, &Request::Status).await?.items;
            ask(data, &Request::Retry(id(&items, number)?)).await?;
            println!("Trying again. `torrent-link-relay-server list` shows the result.");
            Ok(())
        }
        Command::Unpair { name } => {
            let senders = ask(data, &Request::Status).await?.senders;
            let mut matching = senders.iter().filter(|s| s.name == name || s.key == name);
            let found = matching.next().with_context(|| format!("No paired client is called {name}"))?;
            if matching.next().is_some() {
                bail!("Several clients are called {name}. Rename one in its Torrent Link Relay settings first.");
            }
            ask(data, &Request::Unpair(found.key.clone())).await?;
            println!("Removed {name}.");
            Ok(())
        }
    }
}

async fn pair(data: &Path) -> Result<()> {
    let start = ask(data, &Request::OpenPairing).await?;
    let code = start.pairing_code.context("No code was given")?;
    println!("Code:       {} {}", &code[..3], &code[3..]);
    println!("Server:     {}", printable(&start.name));
    if !start.addresses.is_empty() {
        println!("IP address: {}", start.addresses.join(" or "));
    }
    println!("\nOn the client, open Torrent Link Relay, choose this server and type the code.");
    println!("Waiting for it. Press Ctrl+C to cancel.");
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                ask(data, &Request::ClosePairing).await?;
                bail!("Cancelled");
            }
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
        let now = ask(data, &Request::Status).await?;
        // A used code disappears at the moment the new computer is stored.
        if now.pairing_code.as_ref() != Some(&code) {
            let new = now.senders.iter().find(|s| !start.senders.iter().any(|o| o.key == s.key));
            match new.or(now.senders.iter().find(|s| s.online)) {
                Some(s) => println!("Paired with {}.", printable(&s.name)),
                None => bail!("The code ran out. Run the command again for a new one."),
            }
            return Ok(());
        }
    }
}

fn print_status(s: &Status) {
    println!("Torrent Link Relay {} on {}", s.version, printable(&s.name));
    match s.port {
        Some(p) => println!("Receiving on port {p}, {}", s.handing_over),
        None => println!("Not receiving yet"),
    }
    if let Some(p) = &s.problem {
        println!("Problem: {p}");
    }
    if s.senders.is_empty() {
        println!("No client is paired. Run `torrent-link-relay-server pair`.");
    }
    for p in &s.senders {
        println!("{}: {}", printable(&p.name), if p.online { "connected" } else { "not connected" });
    }
    let failed = s.items.iter().filter(|i| i.status == ItemStatus::Failed).count();
    println!("{} in the list, {failed} failed", s.items.len());
    print_not_taken(s);
}

fn print_not_taken(s: &Status) {
    if s.not_taken > 0 {
        println!(
            "\n{} not picked up yet. If this doesn't go away, check that the torrent app watches this folder and can delete files in it.",
            if s.not_taken == 1 { "1 file is".to_string() } else { format!("{} files are", s.not_taken) }
        );
    }
}

fn word(item: &Item) -> &'static str {
    match item.status {
        ItemStatus::Opened => "opened",
        ItemStatus::Failed => "failed",
        _ => "opening",
    }
}

fn id(items: &[Item], number: usize) -> Result<String> {
    let item = number.checked_sub(1).and_then(|n| items.get(n));
    Ok(item.with_context(|| format!("There is no number {number} in the list"))?.id.clone())
}

/// Names come from other people's links, so keep them from controlling the terminal.
fn printable(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}
