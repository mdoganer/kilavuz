// Throwaway spike: GlobalShortcuts portal press/release on KDE Wayland.
use ashpd::desktop::global_shortcuts::{BindShortcutsOptions, GlobalShortcuts, NewShortcut};
use ashpd::desktop::CreateSessionOptions;
use futures_util::StreamExt;
use std::time::Instant;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var("REGISTER").is_ok() {
        let r = ashpd::register_host_app("app.kilavuz.desktop".try_into()?).await;
        println!("register_host_app: {r:?}");
    }
    let gs = GlobalShortcuts::new().await?;
    println!("portal version {}", gs.version());
    let session = gs.create_session(CreateSessionOptions::default()).await?;
    let shortcut = NewShortcut::new("talk", "Talk to Kılavuz").preferred_trigger("CTRL+SHIFT+g");
    let t = Instant::now();
    let bound = gs.bind_shortcuts(&session, &[shortcut], None, BindShortcutsOptions::default()).await?.response()?;
    println!("bound in {:?}: {:?}", t.elapsed(), bound.shortcuts().iter().map(|s| (s.id().to_string(), s.trigger_description().to_string())).collect::<Vec<_>>());
    let mut act = gs.receive_activated().await?;
    let mut deact = gs.receive_deactivated().await?;
    let start = Instant::now();
    let deadline = tokio::time::sleep(std::time::Duration::from_secs(40));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            Some(a) = act.next() => println!("{:>6} ms ACTIVATED {}", start.elapsed().as_millis(), a.shortcut_id()),
            Some(d) = deact.next() => println!("{:>6} ms DEACTIVATED {}", start.elapsed().as_millis(), d.shortcut_id()),
            _ = &mut deadline => break,
        }
    }
    Ok(())
}
