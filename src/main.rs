mod capture;
mod protocol;
mod sender;
mod receiver;

use clap::{Parser, Subcommand};
use std::process::{Child, Command, Stdio};
use std::{env, io, process};

#[derive(Parser)]
#[command(name = "minih_tool")]
#[command(about = "局域网屏幕共享工具")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// 作为发送端共享屏幕
    Send {
        /// 目标地址 (例如: 192.168.1.100:8080)
        #[arg(short, long)]
        target: String,

        /// 绑定地址 (默认: 0.0.0.0:0)
        #[arg(short, long, default_value = "0.0.0.0:0")]
        bind: String,

        /// 图像质量 (1-100)
        #[arg(short, long, default_value = "80")]
        quality: u8,

        /// 目标宽度
        #[arg(long, default_value = "1920")]
        width: u32,

        /// 目标高度
        #[arg(long, default_value = "1080")]
        height: u32,

        /// 目标帧率
        #[arg(short, long, default_value = "10")]
        fps: u32,

        /// 运行为守护进程
        #[arg(short, long)]
        daemon: bool,

    },
    /// 作为接收端观看屏幕
    Receive {
        /// 监听地址 (例如: 0.0.0.0:8080)
        #[arg(short, long, default_value = "0.0.0.0:9999")]
        bind: String,
        /// 运行为守护进程
        #[arg(short, long)]
        daemon: bool,
    },
}

pub fn start_as_daemon(args: &[String]) -> io::Result<Child> {
    let exe_path = env::current_exe()?;
    println!("Starting as daemon: {:?},args:{:?}", exe_path, args);
    let mut command = Command::new(exe_path);
    Ok(command.args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(Stdio::null()).spawn()?)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Send { target, bind, quality, width, height, fps, daemon } => {
            if daemon {
                let args = vec!["send".to_string(), "--target".to_string(), target, "--bind".to_string(), bind, "--quality".to_string(), quality.to_string(), "--width".to_string(), width.to_string(), "--height".to_string(), height.to_string(), "--fps".to_string(), fps.to_string()];
                let child = start_as_daemon(&args)?;
                println!("服务已在后台启动，PID: {:?}", child.id());
                return Ok(());
            }
            if quality > 100 {
                eprintln!("错误: 质量参数必须在 1-100 之间");
                process::exit(1);
            }

            let mut sender = sender::ScreenSender::new(&bind, &target, quality, width, height)
                .await?;

            if let Err(e) = sender.start_streaming(fps).await {
                eprintln!("发送错误: {}", e);
                process::exit(1);
            }
        }
        Commands::Receive { bind, daemon } => {
            if daemon {
                let args = vec!["receive".to_string(), "--bind".to_string(), bind];
                let child = start_as_daemon(&args)?;
                println!("服务已在后台启动，PID: {:?}", child.id());
                return Ok(());
            }
            let mut receiver = receiver::ScreenReceiver::new(&bind).await?;
            if let Err(e) = receiver.run_with_interval().await {
                eprintln!("接收错误: {}", e);
                process::exit(1);
            }
        }
    }
    Ok(())
}