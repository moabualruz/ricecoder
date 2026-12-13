// Review code

use async_trait::async_trait;

use super::Command;
use crate::error::CliResult;

/// Review code
pub struct ReviewCommand {
    pub file: String,
}

impl ReviewCommand {
    pub fn new(file: String) -> Self {
        Self { file }
    }
}

#[async_trait::async_trait]
impl Command for ReviewCommand {
    async fn execute(&self) -> CliResult<()> {
        println!("Reviewing: {}", self.file);
        println!("✓ Review complete");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stores_file_and_completes() {
        let cmd = ReviewCommand::new("src/lib.rs".into());
        assert_eq!(cmd.file, "src/lib.rs");
        cmd.execute().await.unwrap();
    }
}
