use std::error::Error;

use robusta_ast_tools::write_generated;

fn main() -> Result<(), Box<dyn Error>> {
    write_generated()?;
    Ok(())
}
