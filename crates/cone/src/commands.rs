use std::io::{self, Write};

use tokio_stream::StreamExt;

use crate::{
    cli::{ApplyArgs, Args, Command, StatusArgs, StreamArgs},
    client::Client,
    format,
};

pub async fn execute(args: Args) -> anyhow::Result<()> {
    let mut client = Client::connect(&args.socket).await?;
    let stdout = io::stdout();
    let mut output = stdout.lock();

    match args.command {
        Command::Status(args) => get_status(&mut client, &args, &mut output).await?,
        Command::Apply(args) => set_mode(&mut client, &args, &mut output).await?,
        Command::Events(args) => get_events(&mut client, args, &mut output).await?,
    }
    Ok(())
}

async fn get_status(
    client: &mut Client,
    args: &StatusArgs,
    output: &mut impl Write,
) -> anyhow::Result<()> {
    let response = client.get_status().await?;
    writeln!(output, "{}", format::status(&response, args.output.format)?)?;
    Ok(())
}

async fn set_mode(
    client: &mut Client,
    args: &ApplyArgs,
    output: &mut impl Write,
) -> anyhow::Result<()> {
    let response = client.set_mode(args.into()).await?;
    writeln!(output, "{}", format::mode(&response, args.output.format)?)?;
    Ok(())
}

async fn get_events(
    client: &mut Client,
    args: StreamArgs,
    output: &mut impl Write,
) -> anyhow::Result<()> {
    let mut stream = client.stream_events().await?;

    while let Some(event) = stream.next().await {
        let event = event?;
        let formatted = format::event(&event, args.output.format)?;
        if !formatted.is_empty() {
            writeln!(output, "{formatted}")?;
        }
        output.flush()?;

        if !args.watch {
            break;
        }
    }

    Ok(())
}
