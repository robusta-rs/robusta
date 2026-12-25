use std::{error::Error, fs::File, io::Write};

use handlebars::{Handlebars, RenderError};
use robusta_tasks_common::{project_root, rust_fmt};

use crate::Context;

const RULE_TEMPLATE: &str = include_str!("../template.txt");

pub struct Template<'a> {
    context: &'a Context,
    registry: Handlebars<'a>,
}

impl<'a> Template<'a> {
    pub fn with_context(context: &'a Context) -> Self {
        let mut registry = Handlebars::new();
        registry.register_escape_fn(handlebars::no_escape);
        Self { context, registry }
    }

    pub fn render(&self) -> Result<(), Box<dyn Error>> {
        let formatted = rust_fmt(&self.rendered()?)?;
        let out_path =
            format!("crates/robusta_linter/src/rules/{}.rs", self.context.snake_rule_name);
        File::create_new(project_root().join(&out_path))
            .and_then(|mut file| file.write_all(formatted.as_bytes()))
            .map_err(|error| format!("failed to create {out_path}: {error}"))?;
        println!("Saved file to {out_path}");

        Ok(())
    }

    fn rendered(&self) -> Result<String, RenderError> {
        self.registry.render_template(RULE_TEMPLATE, &handlebars::to_json(self.context))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_render_snapshot() {
        let ctx = Context::new("my-rule");
        let rendered = Template::with_context(&ctx).rendered().expect("Failed to render template");

        insta::assert_snapshot!("rulegen_template_render", rendered);
    }
}
