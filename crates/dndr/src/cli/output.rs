use serde::Serialize;

use super::Fail;

pub trait Output {
    fn out(&mut self, s: &str);
    fn err(&mut self, s: &str);
}

impl dyn Output + '_ {
    pub fn line(&mut self, s: &str) {
        self.out(s);
        self.out("\n");
    }

    pub fn note(&mut self, s: &str) {
        self.err(s);
        self.err("\n");
    }

    pub fn json<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Fail> {
        let s = serde_json::to_string(value).map_err(|e| Fail::Other(e.to_string()))?;
        self.line(&s);
        Ok(())
    }

    pub fn show<T: Serialize + ?Sized>(
        &mut self,
        json: bool,
        value: &T,
        text: impl FnOnce(&T, &mut dyn Output),
    ) -> Result<(), Fail> {
        if json {
            self.json(value)
        } else {
            text(value, self);
            Ok(())
        }
    }
}

pub struct Std;

impl Output for Std {
    fn out(&mut self, s: &str) {
        use std::io::Write;
        let _ = std::io::stdout().lock().write_all(s.as_bytes());
    }

    fn err(&mut self, s: &str) {
        use std::io::Write;
        let _ = std::io::stderr().lock().write_all(s.as_bytes());
    }
}

#[derive(Debug, Default)]
pub struct Captured {
    pub out: String,
    pub err: String,
}

impl Output for Captured {
    fn out(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn err(&mut self, s: &str) {
        self.err.push_str(s);
    }
}
