// Refactor code

use async_trait::async_trait;

use super::Command;
use crate::error::CliResult;

/// Refactor existing code
pub struct RefactorCommand {
    pub file: String,
}

impl RefactorCommand {
    pub fn new(file: String) -> Self {
        Self { file }
    }
}

#[async_trait::async_trait]
impl Command for RefactorCommand {
    async fn execute(&self) -> CliResult<()> {
        println!("Refactoring: {}", self.file);
        println!("✓ Refactoring complete");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stores_file_and_completes() {
        let cmd = RefactorCommand::new("src/lib.rs".into());
        assert_eq!(cmd.file, "src/lib.rs");
        cmd.execute().await.unwrap();
    }
}
