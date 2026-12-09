use sb_store::redact::Redactor;

#[test]
fn redact_positives_and_negatives() {
    let redactor = Redactor::new(&["CUSTOM_[0-9]{6}".to_string()]).expect("build redactor");

    let positives: Vec<(&str, &str)> = vec![
        (
            "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----",
            "«redacted:private_key»",
        ),
        (
            "key is sk-ant-api03-abcdefghijklmnopqrstuvwx1234",
            "«redacted:anthropic_key»",
        ),
        (
            "openai sk-proj-abcdefghijklmnopqrstuvwxyz1234",
            "«redacted:openai_key»",
        ),
        (
            "google AIzaSyDaGmWKa4JsXZ-HjGw7ISLn_3namBGewQe",
            "«redacted:google_api_key»",
        ),
        (
            "ghp_1234567890abcdefghijklmnopqrstuvwxyzABCD",
            "«redacted:github_token»",
        ),
        (
            "github_pat_1234567890abcdefghijklmnop",
            "«redacted:github_token»",
        ),
        ("aws AKIAIOSFODNN7EXAMPLE", "«redacted:aws_key»"),
        ("slack xoxb-1234567890-abcdef", "«redacted:slack_token»"),
        (
            "jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
            "«redacted:jwt»",
        ),
        (
            "Authorization: Bearer super_secret_token_here",
            "Authorization: Bearer «redacted:auth_header»",
        ),
        (
            "https://alice:hunter2@example.com/repo.git",
            "https://«redacted:url_credentials»@example.com/repo.git",
        ),
        (
            "DB_PASSWORD=my_secret_value",
            "DB_PASSWORD=«redacted:secret»",
        ),
        ("token: abcdef123456", "token=«redacted:secret»"),
        ("value CUSTOM_123456 end", "value «redacted:custom» end"),
    ];

    for (input, expected_substr) in positives {
        let out = redactor.redact(input);
        assert!(
            out.contains(expected_substr),
            "expected `{expected_substr}` in `{out}` for `{input}`"
        );
    }

    let negatives = [
        "normal command: npm test --watch=false",
        "path C:\\Users\\maya\\src\\shop\\package.json",
        "sk-short",
        "https://github.com/switchbay-app/switchbay",
        "Authorization: CustomScheme",
        "CUSTOM_123",
    ];

    for input in negatives {
        assert_eq!(
            redactor.redact(input),
            input,
            "negative case should not be altered: {input}"
        );
    }
}
