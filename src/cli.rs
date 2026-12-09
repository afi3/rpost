pub const HELP: &str = "\
Usage: rp [OPTIONS]

Options:
  -h, --help     Tampilkan pesan bantuan ini
  -V, --version  Tampilkan versi aplikasi";

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Run,
    Version,
    Help,
}

pub fn parse(args: impl Iterator<Item = String>) -> Result<Action, String> {
    let args: Vec<String> = args.collect();

    match args.as_slice() {
        [] => Ok(Action::Run),
        [flag] => match flag.as_str() {
            "-V" | "--version" => Ok(Action::Version),
            "-h" | "--help" => Ok(Action::Help),
            unknown => Err(format!("Unknown argument: '{unknown}'. Use --help")),
        },
        _ => Err("Too many arguments. Use --help.".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_flag_recognize() {
        assert!(matches!(
            parse(std::iter::empty::<String>()),
            Ok(Action::Run)
        ));
    }

    #[test]
    fn version_flags_are_recognized() {
        for flag in ["-V", "--version"] {
            let action = parse([flag.to_string()].into_iter()).unwrap();
            assert!(matches!(action, Action::Version));
        }
    }

    #[test]
    fn help_flags_are_recognized() {
        for flag in ["-h", "--help"] {
            let action = parse([flag.to_string()].into_iter()).unwrap();
            assert!(matches!(action, Action::Help));
        }
    }

    #[test]
    fn test_error_flag() {
        assert_eq!(
            parse(["--foo".to_string()].into_iter()).unwrap_err(),
            "Unknown argument: '--foo'. Use --help"
        );

        let err_many = parse(["-V".to_string(), "-h".to_string()].into_iter()).unwrap_err();
        assert!(!err_many.is_empty());
    }
}
