//! Where an export file comes from: one list for every app. Each source names the formats its export
//! uses, the steps to make the file, and whether it is made on a computer and is a plain file.

use crate::Format;

/// One source in the picker. `id` is the stable string the web layer uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub id: &'static str,
    pub name: &'static str,
    pub formats: &'static [Format],
    /// The steps to make the export file, one short sentence each.
    pub steps: &'static [&'static str],
    /// The file is made on a computer.
    pub computer: bool,
    /// It is not encrypted, so it has to be deleted afterwards.
    pub plain_file: bool,
}

impl Source {
    pub fn format_ids(&self) -> Vec<&'static str> {
        self.formats.iter().map(|f| f.id()).collect()
    }
}

pub const SOURCES: &[Source] = &[
    Source {
        id: "chrome",
        name: "Chrome",
        formats: &[Format::ChromeCsv],
        steps: &[
            "In Chrome open the menu, then Passwords and autofill, then Google Password Manager.",
            "Choose Settings there, and Download file under Export passwords.",
            "Save the .csv file.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "apple-passwords",
        name: "Apple Passwords",
        formats: &[Format::SafariCsv],
        steps: &[
            "On a Mac open the Passwords app.",
            "In the menu bar choose File, then Export All Passwords to File.",
            "Save the .csv file.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "1password",
        name: "1Password",
        formats: &[Format::OnePux, Format::OnePasswordCsv],
        steps: &[
            "Open the 1Password app on your computer.",
            "Choose File, then Export, then your account. On Windows it is under the three dots at the top.",
            "Choose 1PUX: it brings everything. A .csv has only logins and passwords.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "bitwarden",
        name: "Bitwarden",
        formats: &[Format::BitwardenJson, Format::BitwardenCsv],
        steps: &[
            "In the Bitwarden web vault open Settings, then Export. In the extension: Settings, Vault options, Export vault.",
            "Choose .json as the file format, not the encrypted one.",
            "Save the file.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "edge",
        name: "Edge",
        formats: &[Format::ChromeCsv],
        steps: &[
            "In Edge open Settings, then Passwords.",
            "Open the menu with the three dots at the top of the list and choose Export passwords.",
            "Save the .csv file.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "firefox",
        name: "Firefox",
        formats: &[Format::FirefoxCsv],
        steps: &[
            "In Firefox open the menu, then Passwords.",
            "Open the menu with the three dots at the top right and choose Export passwords.",
            "Save the .csv file.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "lastpass",
        name: "LastPass",
        formats: &[Format::LastpassCsv],
        steps: &[
            "Sign in to LastPass in your browser and open Advanced Options, then Export.",
            "Confirm it in the email you get, and choose Export again.",
            "Save the .csv file. Do you see text in the browser instead: save that page as a .csv file.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "dashlane",
        name: "Dashlane",
        formats: &[Format::DashlaneCsv, Format::DashlaneJson],
        steps: &[
            "In Dashlane's web app open the Vault menu at the top left, then Settings, then Export data.",
            "Choose Export to CSV.",
            "Choose the .zip file you got: Pass reads all of it. If it was unpacked, choose the .csv files in it one by one.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "proton-pass",
        name: "Proton Pass",
        formats: &[Format::ProtonJson, Format::ProtonCsv],
        steps: &[
            "In Proton Pass open Settings, then the tab Export.",
            "Choose the ZIP that is not encrypted.",
            "Press Export and save the file.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "nordpass",
        name: "NordPass",
        formats: &[Format::NordpassCsv],
        steps: &[
            "In NordPass open Settings, with the cog at the top.",
            "Under Import and Export choose Export, and type your master password.",
            "Save the .csv file.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "keeper",
        name: "Keeper",
        formats: &[Format::KeeperJson, Format::KeeperCsv],
        steps: &[
            "In the Keeper web vault open Settings, then Export.",
            "Choose .json: it brings the most.",
            "Save the file.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "brave",
        name: "Brave, Opera, Vivaldi",
        formats: &[Format::ChromeCsv],
        steps: &[
            "In the browser's settings open the passwords.",
            "Choose Export passwords.",
            "Save the .csv file.",
        ],
        computer: true,
        plain_file: true,
    },
    Source {
        id: "keepass",
        name: "KeePass",
        formats: &[Format::Kdbx, Format::KeepassXml, Format::KeepassCsv],
        steps: &[
            "Choose the .kdbx file itself, nothing has to be exported.",
            "You need its master password.",
        ],
        computer: false,
        plain_file: false,
    },
    Source {
        id: "beebeeb",
        name: "Beebeeb Pass",
        formats: &[Format::Beebeeb],
        steps: &[
            "Choose the file you exported from Beebeeb Pass.",
            "You need the password of that file.",
        ],
        computer: false,
        plain_file: false,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_but_cxf_stands_under_a_source() {
        for f in Format::ALL {
            if f == Format::Cxf {
                continue;
            }
            assert!(
                SOURCES.iter().any(|s| s.formats.contains(&f)),
                "format {:?} stands under no source",
                f
            );
        }
    }

    #[test]
    fn a_step_is_short() {
        for s in SOURCES {
            assert!(!s.steps.is_empty(), "source {} has no steps", s.id);
            for step in s.steps {
                assert!(
                    step.len() <= 130,
                    "step of {} is {} letters: {}",
                    s.id,
                    step.len(),
                    step
                );
                assert!(!step.contains("http"), "step of {} has an address", s.id);
            }
        }
    }

    #[test]
    fn source_ids_are_unique() {
        let mut ids: Vec<&str> = SOURCES.iter().map(|s| s.id).collect();
        ids.sort();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }

    #[test]
    fn a_proton_export_under_another_name_is_proton() {
        let data = include_bytes!("../tests/fixtures/proton-3-vaults.json");
        assert_eq!(crate::guess("export.json", data), Some(Format::ProtonJson));
    }

    #[test]
    fn a_bitwarden_export_stays_bitwarden() {
        let data = include_bytes!("../tests/fixtures/bitwarden.json");
        assert_eq!(
            crate::guess("bitwarden_export.json", data),
            Some(Format::BitwardenJson)
        );
        assert_eq!(
            crate::guess("export.json", data),
            Some(Format::BitwardenJson)
        );
    }
}
