//! The local providers: the presets under the network policy, the route of a model, and the reading of a model list.

use std::net::IpAddr;

use lume_core::ai::ProviderSource;
use lume_core::ai::catalog::CatalogError;
use lume_core::ai::local::{
    Destination, LocalModelsRequest, LocalPreset, ModelRoute, parse_local_models,
};
use lume_core::ai::model::ModelReference;
use lume_core::ai::network::{
    AddressClass, BUILTIN_APPROVALS, EndpointError, check_addresses, check_endpoint_in, classify,
    parse_url,
};
use lume_core::ai::openrouter::validated_model_id;
use lume_core::limits::local_provider::MAXIMUM_MODELS;

#[test]
fn each_preset_reaches_loopback_on_its_own_port_only() {
    for (preset, port) in [(LocalPreset::Ollama, 11434), (LocalPreset::LmStudio, 1234)] {
        let approvals = [preset.approval()];
        let endpoint = parse_url(&preset.base_url()).expect("the preset is an endpoint");
        assert_eq!(endpoint.port, port);
        assert!(check_endpoint_in(&approvals, &endpoint, ProviderSource::Local).is_ok());
        let address: IpAddr = endpoint.host.parse().expect("the host is an address");
        assert_eq!(classify(address), AddressClass::Loopback);
        for refused in [
            "http://127.0.0.1:8080/v1",
            "http://localhost:11434/v1",
            "http://192.168.0.10:11434/v1",
            "https://openrouter.ai/api/v1",
        ] {
            assert_eq!(
                check_endpoint_in(
                    &approvals,
                    &parse_url(refused).expect("it parses"),
                    ProviderSource::Local
                ),
                Err(EndpointError::HostNotApproved),
                "{refused}"
            );
        }
    }
    let other = parse_url(&LocalPreset::LmStudio.base_url()).expect("an endpoint");
    assert_eq!(
        check_endpoint_in(
            &[LocalPreset::Ollama.approval()],
            &other,
            ProviderSource::Local
        ),
        Err(EndpointError::HostNotApproved),
        "one preset does not approve the port of another"
    );
}

#[test]
fn the_remote_approvals_hold_no_local_endpoint_and_a_remote_source_never_reaches_loopback() {
    for preset in LocalPreset::ALL {
        let endpoint = parse_url(&preset.base_url()).expect("an endpoint");
        for source in [ProviderSource::Local, ProviderSource::Remote] {
            assert_eq!(
                check_endpoint_in(BUILTIN_APPROVALS, &endpoint, source),
                Err(EndpointError::HostNotApproved)
            );
        }
    }
    let loopback = ["127.0.0.1".parse().expect("an address")];
    assert_eq!(
        check_addresses(&loopback, ProviderSource::Remote),
        Err(EndpointError::AddressNotAllowed)
    );
}

#[test]
fn a_model_text_names_one_provider_and_reads_back() {
    let remote = ModelRoute::parse("openai/gpt-4o:free").expect("an OpenRouter model");
    assert_eq!(remote.preset(), None);
    assert_eq!(remote.reference().provider_id, "openrouter");
    for (text, preset, model) in [
        ("ollama@llama3.2:3b", LocalPreset::Ollama, "llama3.2:3b"),
        (
            "lm-studio@qwen/qwen3-8b",
            LocalPreset::LmStudio,
            "qwen/qwen3-8b",
        ),
        ("lm-studio@phi@q4_k_m", LocalPreset::LmStudio, "phi@q4_k_m"),
    ] {
        assert!(
            validated_model_id(text).is_err(),
            "{text} is never an OpenRouter identifier"
        );
        let route = ModelRoute::parse(text).expect("a local model");
        assert_eq!(route.preset(), Some(preset));
        assert_eq!(route.model_id(), model);
        assert_eq!(route.choice(), text);
        assert_eq!(
            ModelRoute::from_reference(&route.reference()),
            Some(route.clone())
        );
        assert!(route.label().contains(preset.name()));
    }
}

#[test]
fn a_bad_preset_a_bad_model_and_a_cloud_model_are_refused() {
    for text in [
        "llama3.2",
        "outro@llama3.2",
        "@llama3.2",
        "ollama@",
        "ollama@a b",
        "ollama@<b>",
        "http://10.0.0.1:11434@x",
        "ollama@gemma4:cloud",
        "ollama@gpt-oss:120b-cloud",
        "ollama@glm:CLOUD",
    ] {
        assert!(ModelRoute::parse(text).is_err(), "{text}");
    }
    assert!(ModelRoute::parse("ollama@cloud-notes:7b").is_ok());
    assert!(ModelRoute::parse(&format!("ollama@{}", "a".repeat(129))).is_err());
}

#[test]
fn a_binding_of_a_provider_that_does_not_chat_has_no_route() {
    let reference = |provider: &str, model: &str| ModelReference {
        provider_id: provider.to_string(),
        model_id: model.to_string(),
    };
    assert_eq!(
        ModelRoute::from_reference(&reference("local-embeddings", "nomic-embed")),
        None
    );
    assert_eq!(
        ModelRoute::from_reference(&reference("openrouter", "a/b")),
        Some(ModelRoute::OpenRouter("a/b".to_string())),
        "a stored binding keeps meaning OpenRouter"
    );
}

#[test]
fn a_request_names_a_preset_and_never_an_address() {
    let read = |text: &str| serde_json::from_str::<LocalModelsRequest>(text);
    assert!(read(r#"{"preset":"lm-studio"}"#).is_ok());
    for refused in [
        r#"{"preset":"http://127.0.0.1:11434"}"#,
        r#"{"preset":"ollama","baseUrl":"http://10.0.0.1"}"#,
        r#"{"preset":"ollama","port":22}"#,
        r#"{}"#,
    ] {
        assert!(read(refused).is_err(), "{refused}");
    }
}

#[test]
fn a_model_list_keeps_valid_identifiers_only() {
    let body = br#"{"object":"list","data":[{"id":"qwen3:8b","owned_by":"library"},{"id":"llama3.2:latest"},
        {"id":"llama3.2:latest"},{"id":"gemma4:cloud"},{"id":"<script>"},{"id":7},"x"]}"#;
    let models = parse_local_models(LocalPreset::Ollama, body).expect("a list");
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["ollama@llama3.2:latest", "ollama@qwen3:8b"]);
    assert_eq!(models[0].name, "llama3.2:latest");

    let read = |body: &[u8]| parse_local_models(LocalPreset::Ollama, body);
    assert_eq!(read(br#"{"data":null}"#), Ok(Vec::new()));
    assert_eq!(read(br#"{"data":[]}"#), Ok(Vec::new()));
    for invalid in [&b"<html>"[..], b"{}", br#"{"data":{}}"#] {
        assert_eq!(read(invalid), Err(CatalogError::Invalid));
    }
    let many = vec![r#"{"id":"a"}"#; MAXIMUM_MODELS + 1].join(",");
    assert_eq!(
        read(format!(r#"{{"data":[{many}]}}"#).as_bytes()),
        Err(CatalogError::TooMany)
    );
}

#[test]
fn a_destination_names_where_the_question_goes() {
    let remote = ModelRoute::parse("a/b").expect("a model");
    let local = ModelRoute::parse("ollama@m").expect("a model");
    assert_eq!(Destination::of([]).words(), None);
    let only_local = Destination::of([&local, &local]);
    assert!(!only_local.remote);
    let words = only_local.words().expect("a destination");
    assert!(words.contains("Ollama") && !words.contains("OpenRouter"));
    let both = Destination::of([&remote, &local]);
    assert!(both.remote);
    let words = both.words().expect("a destination");
    assert!(words.contains("Ollama") && words.contains("OpenRouter"));
}
