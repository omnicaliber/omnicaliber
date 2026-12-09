#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = r" Error types."]
pub mod error {
    #[doc = r" Error from a `TryFrom` or `FromStr` implementation."]
    pub struct ConversionError(::std::borrow::Cow<'static, str>);
    impl ::std::error::Error for ConversionError {}
    impl ::std::fmt::Display for ConversionError {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> Result<(), ::std::fmt::Error> {
            ::std::fmt::Display::fmt(&self.0, f)
        }
    }
    impl ::std::fmt::Debug for ConversionError {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> Result<(), ::std::fmt::Error> {
            ::std::fmt::Debug::fmt(&self.0, f)
        }
    }
    impl From<&'static str> for ConversionError {
        fn from(value: &'static str) -> Self {
            Self(value.into())
        }
    }
    impl From<String> for ConversionError {
        fn from(value: String) -> Self {
            Self(value.into())
        }
    }
}
#[doc = "Decode a source document into mapped prose fragments."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Decode a source document into mapped prose fragments.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Request\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"operation\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"operation\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"adapt\""]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"description\": \"Opaque snapshot the adapter must echo back unchanged.\","]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AdaptRequest {
    #[doc = "Exported adapter, rule, or reporter name within the worker."]
    pub export: ::std::string::String,
    pub operation: AdaptRequestOperation,
    #[doc = "Caller-supplied options, validated against the export's own schema."]
    pub options: RecordUnknown,
    #[doc = "Protocol version; always 1 for this schema."]
    pub protocol: i64,
    #[doc = "Opaque snapshot the adapter must echo back unchanged."]
    pub snapshot: Snapshot,
    pub source: ::std::string::String,
}
impl ::std::convert::From<&AdaptRequest> for AdaptRequest {
    fn from(value: &AdaptRequest) -> Self {
        value.clone()
    }
}
#[doc = "`AdaptRequestOperation`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"string\","]
#[doc = "  \"enum\": ["]
#[doc = "    \"adapt\""]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum AdaptRequestOperation {
    #[serde(rename = "adapt")]
    Adapt,
}
impl ::std::convert::From<&Self> for AdaptRequestOperation {
    fn from(value: &AdaptRequestOperation) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for AdaptRequestOperation {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Adapt => f.write_str("adapt"),
        }
    }
}
impl ::std::str::FromStr for AdaptRequestOperation {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "adapt" => Ok(Self::Adapt),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for AdaptRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for AdaptRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for AdaptRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`AdaptResponse`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Response\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"result\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"result\": {"]
#[doc = "      \"$ref\": \"#/$defs/Adapted\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AdaptResponse {
    pub id: ::std::string::String,
    pub protocol: i64,
    pub result: Adapted,
    pub version: ::std::string::String,
}
impl ::std::convert::From<&AdaptResponse> for AdaptResponse {
    fn from(value: &AdaptResponse) -> Self {
        value.clone()
    }
}
#[doc = "`adapt` result. `snapshot` is the opaque value from the request, echoed\nunchanged so the host can confirm identity; its shape is not reinterpreted."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"`adapt` result. `snapshot` is the opaque value from the request, echoed\\nunchanged so the host can confirm identity; its shape is not reinterpreted.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"fragments\","]
#[doc = "    \"snapshot\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"fragments\": {"]
#[doc = "      \"description\": \"Fragments in document order; `null` marks a block separator.\","]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"anyOf\": ["]
#[doc = "          {"]
#[doc = "            \"$ref\": \"#/$defs/MappedText\""]
#[doc = "          },"]
#[doc = "          {"]
#[doc = "            \"type\": \"null\""]
#[doc = "          }"]
#[doc = "        ]"]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"snapshot\": {}"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Adapted {
    #[doc = "Fragments in document order; `null` marks a block separator."]
    pub fragments: ::std::vec::Vec<::std::option::Option<MappedText>>,
    pub snapshot: ::serde_json::Value,
}
impl ::std::convert::From<&Adapted> for Adapted {
    fn from(value: &Adapted) -> Self {
        value.clone()
    }
}
#[doc = "`AvailableSource`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capabilities\","]
#[doc = "    \"path\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capabilities\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"path\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AvailableSource {
    pub capabilities: ::std::vec::Vec<::std::string::String>,
    pub path: ::std::string::String,
}
impl ::std::convert::From<&AvailableSource> for AvailableSource {
    fn from(value: &AvailableSource) -> Self {
        value.clone()
    }
}
#[doc = "`BooleanValue`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"kind\","]
#[doc = "    \"value\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"kind\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"value\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BooleanValue {
    pub kind: ::std::string::String,
    pub value: bool,
}
impl ::std::convert::From<&BooleanValue> for BooleanValue {
    fn from(value: &BooleanValue) -> Self {
        value.clone()
    }
}
#[doc = "Run a rule over decoded prose and return findings."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Run a rule over decoded prose and return findings.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Request\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"operation\","]
#[doc = "    \"prose\","]
#[doc = "    \"snapshot\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"operation\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"check\""]
#[doc = "    },"]
#[doc = "    \"prose\": {"]
#[doc = "      \"$ref\": \"#/$defs/Prose\""]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CheckRequest {
    #[doc = "Exported adapter, rule, or reporter name within the worker."]
    pub export: ::std::string::String,
    pub operation: CheckRequestOperation,
    #[doc = "Caller-supplied options, validated against the export's own schema."]
    pub options: RecordUnknown,
    pub prose: Prose,
    #[doc = "Protocol version; always 1 for this schema."]
    pub protocol: i64,
    pub snapshot: Snapshot,
}
impl ::std::convert::From<&CheckRequest> for CheckRequest {
    fn from(value: &CheckRequest) -> Self {
        value.clone()
    }
}
#[doc = "`CheckRequestOperation`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"string\","]
#[doc = "  \"enum\": ["]
#[doc = "    \"check\""]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum CheckRequestOperation {
    #[serde(rename = "check")]
    Check,
}
impl ::std::convert::From<&Self> for CheckRequestOperation {
    fn from(value: &CheckRequestOperation) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for CheckRequestOperation {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Check => f.write_str("check"),
        }
    }
}
impl ::std::str::FromStr for CheckRequestOperation {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "check" => Ok(Self::Check),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for CheckRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for CheckRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for CheckRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`CheckResponse`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Response\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"result\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"result\": {"]
#[doc = "      \"$ref\": \"#/$defs/Checked\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CheckResponse {
    pub id: ::std::string::String,
    pub protocol: i64,
    pub result: Checked,
    pub version: ::std::string::String,
}
impl ::std::convert::From<&CheckResponse> for CheckResponse {
    fn from(value: &CheckResponse) -> Self {
        value.clone()
    }
}
#[doc = "`check` result: every finding the rule produced."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"`check` result: every finding the rule produced.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"findings\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"findings\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/Finding\""]
#[doc = "      }"]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Checked {
    pub findings: ::std::vec::Vec<Finding>,
}
impl ::std::convert::From<&Checked> for Checked {
    fn from(value: &Checked) -> Self {
        value.clone()
    }
}
#[doc = "`CodeComment`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"context\","]
#[doc = "    \"context_complete\","]
#[doc = "    \"documentation\","]
#[doc = "    \"fragments\","]
#[doc = "    \"span\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"context\": {"]
#[doc = "      \"anyOf\": ["]
#[doc = "        {"]
#[doc = "          \"$ref\": \"#/$defs/Span\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"null\""]
#[doc = "        }"]
#[doc = "      ]"]
#[doc = "    },"]
#[doc = "    \"context_complete\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"documentation\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"fragments\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/MappedText\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"span\": {"]
#[doc = "      \"$ref\": \"#/$defs/Span\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CodeComment {
    pub context: ::std::option::Option<Span>,
    pub context_complete: bool,
    pub documentation: bool,
    pub fragments: ::std::vec::Vec<MappedText>,
    pub span: Span,
}
impl ::std::convert::From<&CodeComment> for CodeComment {
    fn from(value: &CodeComment) -> Self {
        value.clone()
    }
}
#[doc = "`CodeComments`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"comments\","]
#[doc = "    \"complete\","]
#[doc = "    \"errors\","]
#[doc = "    \"identity\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/code-comments@1\""]
#[doc = "    },"]
#[doc = "    \"comments\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/CommentFact\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"complete\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"errors\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"$ref\": \"#/$defs/SourceIdentity\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CodeComments {
    pub capability: ::std::string::String,
    pub comments: ::std::vec::Vec<CommentFact>,
    pub complete: bool,
    pub errors: ::std::vec::Vec<::std::string::String>,
    pub identity: ::std::string::String,
    pub snapshot: Snapshot,
    pub source: SourceIdentity,
}
impl ::std::convert::From<&CodeComments> for CodeComments {
    fn from(value: &CodeComments) -> Self {
        value.clone()
    }
}
#[doc = "`CodeDiagnostic`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"file\","]
#[doc = "    \"message\","]
#[doc = "    \"span\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"file\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"message\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"span\": {"]
#[doc = "      \"$ref\": \"#/$defs/Span\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CodeDiagnostic {
    pub file: ::std::string::String,
    pub message: ::std::string::String,
    pub span: Span,
}
impl ::std::convert::From<&CodeDiagnostic> for CodeDiagnostic {
    fn from(value: &CodeDiagnostic) -> Self {
        value.clone()
    }
}
#[doc = "`CodeDiagnostics`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"complete\","]
#[doc = "    \"coverage\","]
#[doc = "    \"diagnostics\","]
#[doc = "    \"extraction\","]
#[doc = "    \"identity\","]
#[doc = "    \"outcomes\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/code-diagnostics@1\""]
#[doc = "    },"]
#[doc = "    \"complete\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"coverage\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"diagnostics\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/DiagnosticFact\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"extraction\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordUnknown\""]
#[doc = "    },"]
#[doc = "    \"identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"outcomes\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/ExtractionOutcome\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"$ref\": \"#/$defs/SourceIdentity\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CodeDiagnostics {
    pub capability: ::std::string::String,
    pub complete: bool,
    pub coverage: ::std::string::String,
    pub diagnostics: ::std::vec::Vec<DiagnosticFact>,
    pub extraction: RecordUnknown,
    pub identity: ::std::string::String,
    pub outcomes: ::std::vec::Vec<ExtractionOutcome>,
    pub snapshot: Snapshot,
    pub source: SourceIdentity,
}
impl ::std::convert::From<&CodeDiagnostics> for CodeDiagnostics {
    fn from(value: &CodeDiagnostics) -> Self {
        value.clone()
    }
}
#[doc = "Host-validated comment and syntax evidence for semantic rules."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Host-validated comment and syntax evidence for semantic rules.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"context\","]
#[doc = "    \"context_complete\","]
#[doc = "    \"documentation\","]
#[doc = "    \"id\","]
#[doc = "    \"text\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"context\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"context_complete\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"context_id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"documentation\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"text\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct CommentFact {
    pub context: ::std::string::String,
    pub context_complete: bool,
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub context_id: ::std::option::Option<::std::string::String>,
    pub documentation: bool,
    pub id: ::std::string::String,
    pub text: ::std::string::String,
}
impl ::std::convert::From<&CommentFact> for CommentFact {
    fn from(value: &CommentFact) -> Self {
        value.clone()
    }
}
#[doc = "`DecimalValue`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"kind\","]
#[doc = "    \"value\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"kind\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"decimal\""]
#[doc = "    },"]
#[doc = "    \"value\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DecimalValue {
    pub kind: ::std::string::String,
    pub value: ::std::string::String,
}
impl ::std::convert::From<&DecimalValue> for DecimalValue {
    fn from(value: &DecimalValue) -> Self {
        value.clone()
    }
}
#[doc = "Worker-to-host callback during a `decisions@1` check; one JSON line per message."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Worker-to-host callback during a `decisions@1` check; one JSON line per message.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"id\","]
#[doc = "    \"operation\","]
#[doc = "    \"questions\","]
#[doc = "    \"state\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"id\": {"]
#[doc = "      \"description\": \"Unique within this check. Billing identity comes from the host.\","]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"operation\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"decide@1\""]
#[doc = "    },"]
#[doc = "    \"questions\": {"]
#[doc = "      \"description\": \"Named yes/no instructions answered with probabilities in [0, 1].\","]
#[doc = "      \"$ref\": \"#/$defs/RecordString\""]
#[doc = "    },"]
#[doc = "    \"state\": {"]
#[doc = "      \"description\": \"Text evidence, never provider credentials.\","]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DecisionCall {
    #[doc = "Unique within this check. Billing identity comes from the host."]
    pub id: ::std::string::String,
    pub operation: ::std::string::String,
    #[doc = "Named yes/no instructions answered with probabilities in [0, 1]."]
    pub questions: RecordString,
    #[doc = "Text evidence, never provider credentials."]
    pub state: ::std::string::String,
}
impl ::std::convert::From<&DecisionCall> for DecisionCall {
    fn from(value: &DecisionCall) -> Self {
        value.clone()
    }
}
#[doc = "`DecisionReply`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"id\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"error\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"result\": {"]
#[doc = "      \"$ref\": \"#/$defs/DecisionResult\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DecisionReply {
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub result: ::std::option::Option<DecisionResult>,
}
impl ::std::convert::From<&DecisionReply> for DecisionReply {
    fn from(value: &DecisionReply) -> Self {
        value.clone()
    }
}
#[doc = "`DecisionResult`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"answers\","]
#[doc = "    \"model\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"answers\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordFloat64\""]
#[doc = "    },"]
#[doc = "    \"model\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DecisionResult {
    pub answers: RecordFloat64,
    pub model: ::std::string::String,
}
impl ::std::convert::From<&DecisionResult> for DecisionResult {
    fn from(value: &DecisionResult) -> Self {
        value.clone()
    }
}
#[doc = "`DependencyFacts`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"complete\","]
#[doc = "    \"coverage\","]
#[doc = "    \"edges\","]
#[doc = "    \"extraction\","]
#[doc = "    \"identity\","]
#[doc = "    \"nodes\","]
#[doc = "    \"outcomes\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/code-dependencies@1\""]
#[doc = "    },"]
#[doc = "    \"complete\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"coverage\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"edges\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/RelationshipEdge\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"extraction\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordUnknown\""]
#[doc = "    },"]
#[doc = "    \"identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"nodes\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/DependencyNode\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"outcomes\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/ExtractionOutcome\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"$ref\": \"#/$defs/SourceIdentity\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DependencyFacts {
    pub capability: ::std::string::String,
    pub complete: bool,
    pub coverage: ::std::string::String,
    pub edges: ::std::vec::Vec<RelationshipEdge>,
    pub extraction: RecordUnknown,
    pub identity: ::std::string::String,
    pub nodes: ::std::vec::Vec<DependencyNode>,
    pub outcomes: ::std::vec::Vec<ExtractionOutcome>,
    pub snapshot: Snapshot,
    pub source: SourceIdentity,
}
impl ::std::convert::From<&DependencyFacts> for DependencyFacts {
    fn from(value: &DependencyFacts) -> Self {
        value.clone()
    }
}
#[doc = "`DependencyImport`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"file\","]
#[doc = "    \"kind\","]
#[doc = "    \"source\","]
#[doc = "    \"span\","]
#[doc = "    \"target\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"file\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"kind\": {"]
#[doc = "      \"anyOf\": ["]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"runtime\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"type-only\""]
#[doc = "        }"]
#[doc = "      ]"]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"span\": {"]
#[doc = "      \"$ref\": \"#/$defs/Span\""]
#[doc = "    },"]
#[doc = "    \"target\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DependencyImport {
    pub file: ::std::string::String,
    pub kind: DependencyImportKind,
    pub source: ::std::string::String,
    pub span: Span,
    pub target: ::std::string::String,
}
impl ::std::convert::From<&DependencyImport> for DependencyImport {
    fn from(value: &DependencyImport) -> Self {
        value.clone()
    }
}
#[doc = "`DependencyImportKind`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"anyOf\": ["]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"runtime\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"type-only\""]
#[doc = "    }"]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum DependencyImportKind {
    #[serde(rename = "runtime")]
    Runtime,
    #[serde(rename = "type-only")]
    TypeOnly,
}
impl ::std::convert::From<&Self> for DependencyImportKind {
    fn from(value: &DependencyImportKind) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for DependencyImportKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Runtime => f.write_str("runtime"),
            Self::TypeOnly => f.write_str("type-only"),
        }
    }
}
impl ::std::str::FromStr for DependencyImportKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "runtime" => Ok(Self::Runtime),
            "type-only" => Ok(Self::TypeOnly),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for DependencyImportKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for DependencyImportKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for DependencyImportKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`DependencyNode`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"id\","]
#[doc = "    \"kind\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"file\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"kind\": {"]
#[doc = "      \"anyOf\": ["]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"module\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"stdlib\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"terminal\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"unresolved\""]
#[doc = "        }"]
#[doc = "      ]"]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DependencyNode {
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub file: ::std::option::Option<::std::string::String>,
    pub id: ::std::string::String,
    pub kind: DependencyNodeKind,
}
impl ::std::convert::From<&DependencyNode> for DependencyNode {
    fn from(value: &DependencyNode) -> Self {
        value.clone()
    }
}
#[doc = "`DependencyNodeKind`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"anyOf\": ["]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"module\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"stdlib\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"terminal\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"unresolved\""]
#[doc = "    }"]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum DependencyNodeKind {
    #[serde(rename = "module")]
    Module,
    #[serde(rename = "stdlib")]
    Stdlib,
    #[serde(rename = "terminal")]
    Terminal,
    #[serde(rename = "unresolved")]
    Unresolved,
}
impl ::std::convert::From<&Self> for DependencyNodeKind {
    fn from(value: &DependencyNodeKind) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for DependencyNodeKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Module => f.write_str("module"),
            Self::Stdlib => f.write_str("stdlib"),
            Self::Terminal => f.write_str("terminal"),
            Self::Unresolved => f.write_str("unresolved"),
        }
    }
}
impl ::std::str::FromStr for DependencyNodeKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "module" => Ok(Self::Module),
            "stdlib" => Ok(Self::Stdlib),
            "terminal" => Ok(Self::Terminal),
            "unresolved" => Ok(Self::Unresolved),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for DependencyNodeKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for DependencyNodeKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for DependencyNodeKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Dependency extraction operates only on immutable captured files."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Dependency extraction operates only on immutable captured files.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DependencySource {
    pub snapshot: Snapshot,
    pub source: ::std::string::String,
}
impl ::std::convert::From<&DependencySource> for DependencySource {
    fn from(value: &DependencySource) -> Self {
        value.clone()
    }
}
#[doc = "`DiagnosticFact`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"id\","]
#[doc = "    \"message\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"message\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DiagnosticFact {
    pub id: ::std::string::String,
    pub message: ::std::string::String,
}
impl ::std::convert::From<&DiagnosticFact> for DiagnosticFact {
    fn from(value: &DiagnosticFact) -> Self {
        value.clone()
    }
}
#[doc = "One machine-applicable edit: replace the source bytes in `span` with\n`replacement`. Offsets are source bytes on the analyzed snapshot, never decoded\nor normalized prose indices. An empty `replacement` is a deletion; a zero-width\nspan is an insertion."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"One machine-applicable edit: replace the source bytes in `span` with\\n`replacement`. Offsets are source bytes on the analyzed snapshot, never decoded\\nor normalized prose indices. An empty `replacement` is a deletion; a zero-width\\nspan is an insertion.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"replacement\","]
#[doc = "    \"span\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"replacement\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"span\": {"]
#[doc = "      \"$ref\": \"#/$defs/Span\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct Edit {
    pub replacement: ::std::string::String,
    pub span: Span,
}
impl ::std::convert::From<&Edit> for Edit {
    fn from(value: &Edit) -> Self {
        value.clone()
    }
}
#[doc = "Failure response; `error` is a human-readable message."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Failure response; `error` is a human-readable message.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Response\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"error\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"error\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ErrorResponse {
    pub error: ::std::string::String,
    pub id: ::std::string::String,
    pub protocol: i64,
    pub version: ::std::string::String,
}
impl ::std::convert::From<&ErrorResponse> for ErrorResponse {
    fn from(value: &ErrorResponse) -> Self {
        value.clone()
    }
}
#[doc = "Compiler/scanner results retain their own scope instead of asserting a graph."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Compiler/scanner results retain their own scope instead of asserting a graph.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Request\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"files\","]
#[doc = "    \"operation\","]
#[doc = "    \"request_identity\","]
#[doc = "    \"terminals\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"files\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordDependencySource\""]
#[doc = "    },"]
#[doc = "    \"operation\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"extract-code-diagnostics@1\""]
#[doc = "    },"]
#[doc = "    \"request_identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"terminals\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ExtractCodeDiagnosticsRequest {
    #[doc = "Exported adapter, rule, or reporter name within the worker."]
    pub export: ::std::string::String,
    pub files: RecordDependencySource,
    pub operation: ExtractCodeDiagnosticsRequestOperation,
    #[doc = "Caller-supplied options, validated against the export's own schema."]
    pub options: RecordUnknown,
    #[doc = "Protocol version; always 1 for this schema."]
    pub protocol: i64,
    pub request_identity: ::std::string::String,
    pub terminals: ::std::vec::Vec<::std::string::String>,
}
impl ::std::convert::From<&ExtractCodeDiagnosticsRequest> for ExtractCodeDiagnosticsRequest {
    fn from(value: &ExtractCodeDiagnosticsRequest) -> Self {
        value.clone()
    }
}
#[doc = "`ExtractCodeDiagnosticsRequestOperation`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"string\","]
#[doc = "  \"enum\": ["]
#[doc = "    \"extract-code-diagnostics@1\""]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ExtractCodeDiagnosticsRequestOperation {
    #[serde(rename = "extract-code-diagnostics@1")]
    ExtractCodeDiagnostics1,
}
impl ::std::convert::From<&Self> for ExtractCodeDiagnosticsRequestOperation {
    fn from(value: &ExtractCodeDiagnosticsRequestOperation) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for ExtractCodeDiagnosticsRequestOperation {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::ExtractCodeDiagnostics1 => f.write_str("extract-code-diagnostics@1"),
        }
    }
}
impl ::std::str::FromStr for ExtractCodeDiagnosticsRequestOperation {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "extract-code-diagnostics@1" => Ok(Self::ExtractCodeDiagnostics1),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ExtractCodeDiagnosticsRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for ExtractCodeDiagnosticsRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ExtractCodeDiagnosticsRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ExtractCodeDiagnosticsResponse`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Response\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"result\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"result\": {"]
#[doc = "      \"$ref\": \"#/$defs/ExtractedCodeDiagnostics\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ExtractCodeDiagnosticsResponse {
    pub id: ::std::string::String,
    pub protocol: i64,
    pub result: ExtractedCodeDiagnostics,
    pub version: ::std::string::String,
}
impl ::std::convert::From<&ExtractCodeDiagnosticsResponse> for ExtractCodeDiagnosticsResponse {
    fn from(value: &ExtractCodeDiagnosticsResponse) -> Self {
        value.clone()
    }
}
#[doc = "Comment extraction uses original UTF-8 spans; the host supplies all source text."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Comment extraction uses original UTF-8 spans; the host supplies all source text.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Request\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"operation\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"operation\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"extract-comments@1\""]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ExtractCommentsRequest {
    #[doc = "Exported adapter, rule, or reporter name within the worker."]
    pub export: ::std::string::String,
    pub operation: ExtractCommentsRequestOperation,
    #[doc = "Caller-supplied options, validated against the export's own schema."]
    pub options: RecordUnknown,
    #[doc = "Protocol version; always 1 for this schema."]
    pub protocol: i64,
    pub snapshot: Snapshot,
    pub source: ::std::string::String,
}
impl ::std::convert::From<&ExtractCommentsRequest> for ExtractCommentsRequest {
    fn from(value: &ExtractCommentsRequest) -> Self {
        value.clone()
    }
}
#[doc = "`ExtractCommentsRequestOperation`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"string\","]
#[doc = "  \"enum\": ["]
#[doc = "    \"extract-comments@1\""]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ExtractCommentsRequestOperation {
    #[serde(rename = "extract-comments@1")]
    ExtractComments1,
}
impl ::std::convert::From<&Self> for ExtractCommentsRequestOperation {
    fn from(value: &ExtractCommentsRequestOperation) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for ExtractCommentsRequestOperation {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::ExtractComments1 => f.write_str("extract-comments@1"),
        }
    }
}
impl ::std::str::FromStr for ExtractCommentsRequestOperation {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "extract-comments@1" => Ok(Self::ExtractComments1),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ExtractCommentsRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for ExtractCommentsRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ExtractCommentsRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ExtractCommentsResponse`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Response\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"result\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"result\": {"]
#[doc = "      \"$ref\": \"#/$defs/ExtractedComments\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ExtractCommentsResponse {
    pub id: ::std::string::String,
    pub protocol: i64,
    pub result: ExtractedComments,
    pub version: ::std::string::String,
}
impl ::std::convert::From<&ExtractCommentsResponse> for ExtractCommentsResponse {
    fn from(value: &ExtractCommentsResponse) -> Self {
        value.clone()
    }
}
#[doc = "`ExtractDependenciesRequest`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Request\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"files\","]
#[doc = "    \"operation\","]
#[doc = "    \"request_identity\","]
#[doc = "    \"terminals\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"files\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordDependencySource\""]
#[doc = "    },"]
#[doc = "    \"operation\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"extract-dependencies@1\""]
#[doc = "    },"]
#[doc = "    \"request_identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"terminals\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ExtractDependenciesRequest {
    #[doc = "Exported adapter, rule, or reporter name within the worker."]
    pub export: ::std::string::String,
    pub files: RecordDependencySource,
    pub operation: ExtractDependenciesRequestOperation,
    #[doc = "Caller-supplied options, validated against the export's own schema."]
    pub options: RecordUnknown,
    #[doc = "Protocol version; always 1 for this schema."]
    pub protocol: i64,
    pub request_identity: ::std::string::String,
    pub terminals: ::std::vec::Vec<::std::string::String>,
}
impl ::std::convert::From<&ExtractDependenciesRequest> for ExtractDependenciesRequest {
    fn from(value: &ExtractDependenciesRequest) -> Self {
        value.clone()
    }
}
#[doc = "`ExtractDependenciesRequestOperation`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"string\","]
#[doc = "  \"enum\": ["]
#[doc = "    \"extract-dependencies@1\""]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ExtractDependenciesRequestOperation {
    #[serde(rename = "extract-dependencies@1")]
    ExtractDependencies1,
}
impl ::std::convert::From<&Self> for ExtractDependenciesRequestOperation {
    fn from(value: &ExtractDependenciesRequestOperation) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for ExtractDependenciesRequestOperation {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::ExtractDependencies1 => f.write_str("extract-dependencies@1"),
        }
    }
}
impl ::std::str::FromStr for ExtractDependenciesRequestOperation {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "extract-dependencies@1" => Ok(Self::ExtractDependencies1),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ExtractDependenciesRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for ExtractDependenciesRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ExtractDependenciesRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ExtractDependenciesResponse`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Response\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"result\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"result\": {"]
#[doc = "      \"$ref\": \"#/$defs/ExtractedDependencies\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ExtractDependenciesResponse {
    pub id: ::std::string::String,
    pub protocol: i64,
    pub result: ExtractedDependencies,
    pub version: ::std::string::String,
}
impl ::std::convert::From<&ExtractDependenciesResponse> for ExtractDependenciesResponse {
    fn from(value: &ExtractDependenciesResponse) -> Self {
        value.clone()
    }
}
#[doc = "`ExtractedCodeDiagnostics`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"coverage\","]
#[doc = "    \"diagnostics\","]
#[doc = "    \"outcomes\","]
#[doc = "    \"producer\","]
#[doc = "    \"request_identity\","]
#[doc = "    \"scanned\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"coverage\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"diagnostics\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/CodeDiagnostic\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"outcomes\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/ExtractionOutcome\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"producer\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"request_identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"scanned\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ExtractedCodeDiagnostics {
    pub coverage: ::std::string::String,
    pub diagnostics: ::std::vec::Vec<CodeDiagnostic>,
    pub outcomes: ::std::vec::Vec<ExtractionOutcome>,
    pub producer: ::std::string::String,
    pub request_identity: ::std::string::String,
    pub scanned: ::std::vec::Vec<::std::string::String>,
}
impl ::std::convert::From<&ExtractedCodeDiagnostics> for ExtractedCodeDiagnostics {
    fn from(value: &ExtractedCodeDiagnostics) -> Self {
        value.clone()
    }
}
#[doc = "`ExtractedComments`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"comments\","]
#[doc = "    \"errors\","]
#[doc = "    \"snapshot\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"comments\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/CodeComment\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"errors\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ExtractedComments {
    pub comments: ::std::vec::Vec<CodeComment>,
    pub errors: ::std::vec::Vec<::std::string::String>,
    pub snapshot: Snapshot,
}
impl ::std::convert::From<&ExtractedComments> for ExtractedComments {
    fn from(value: &ExtractedComments) -> Self {
        value.clone()
    }
}
#[doc = "`ExtractedDependencies`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"imports\","]
#[doc = "    \"nodes\","]
#[doc = "    \"outcomes\","]
#[doc = "    \"producer\","]
#[doc = "    \"request_identity\","]
#[doc = "    \"scanned\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"imports\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/DependencyImport\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"nodes\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/DependencyNode\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"outcomes\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/ExtractionOutcome\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"producer\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"request_identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"scanned\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ExtractedDependencies {
    pub imports: ::std::vec::Vec<DependencyImport>,
    pub nodes: ::std::vec::Vec<DependencyNode>,
    pub outcomes: ::std::vec::Vec<ExtractionOutcome>,
    pub producer: ::std::string::String,
    pub request_identity: ::std::string::String,
    pub scanned: ::std::vec::Vec<::std::string::String>,
}
impl ::std::convert::From<&ExtractedDependencies> for ExtractedDependencies {
    fn from(value: &ExtractedDependencies) -> Self {
        value.clone()
    }
}
#[doc = "`ExtractionOutcome`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"reason\","]
#[doc = "    \"status\","]
#[doc = "    \"target\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"reason\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"status\": {"]
#[doc = "      \"anyOf\": ["]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"failed\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"inconclusive\""]
#[doc = "        }"]
#[doc = "      ]"]
#[doc = "    },"]
#[doc = "    \"target\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ExtractionOutcome {
    pub reason: ::std::string::String,
    pub status: ExtractionOutcomeStatus,
    pub target: ::std::string::String,
}
impl ::std::convert::From<&ExtractionOutcome> for ExtractionOutcome {
    fn from(value: &ExtractionOutcome) -> Self {
        value.clone()
    }
}
#[doc = "`ExtractionOutcomeStatus`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"anyOf\": ["]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"failed\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"inconclusive\""]
#[doc = "    }"]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ExtractionOutcomeStatus {
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "inconclusive")]
    Inconclusive,
}
impl ::std::convert::From<&Self> for ExtractionOutcomeStatus {
    fn from(value: &ExtractionOutcomeStatus) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for ExtractionOutcomeStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Failed => f.write_str("failed"),
            Self::Inconclusive => f.write_str("inconclusive"),
        }
    }
}
impl ::std::str::FromStr for ExtractionOutcomeStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "failed" => Ok(Self::Failed),
            "inconclusive" => Ok(Self::Inconclusive),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ExtractionOutcomeStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for ExtractionOutcomeStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ExtractionOutcomeStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "One optional round, negotiated by `omnicaliber/plan-inputs@1`."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"One optional round, negotiated by `omnicaliber/plan-inputs@1`.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"selection\","]
#[doc = "    \"supported\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"selection\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"supported\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FactCapability {
    pub capability: ::std::string::String,
    pub selection: ::std::string::String,
    pub supported: bool,
}
impl ::std::convert::From<&FactCapability> for FactCapability {
    fn from(value: &FactCapability) -> Self {
        value.clone()
    }
}
#[doc = "Original field address within the single root record."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Original field address within the single root record.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"coarse\","]
#[doc = "    \"pointer\","]
#[doc = "    \"span\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"coarse\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"pointer\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"span\": {"]
#[doc = "      \"$ref\": \"#/$defs/Span\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FieldLocation {
    pub coarse: bool,
    pub pointer: ::std::string::String,
    pub span: Span,
}
impl ::std::convert::From<&FieldLocation> for FieldLocation {
    fn from(value: &FieldLocation) -> Self {
        value.clone()
    }
}
#[doc = "One rule finding over a span of the analyzed representation."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"One rule finding over a span of the analyzed representation.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"message\","]
#[doc = "    \"span\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"fix\": {"]
#[doc = "      \"description\": \"Optional machine-applicable remedy; absent when the rule only diagnoses.\","]
#[doc = "      \"$ref\": \"#/$defs/Fix\""]
#[doc = "    },"]
#[doc = "    \"message\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"span\": {"]
#[doc = "      \"$ref\": \"#/$defs/Span\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    #[doc = "Optional machine-applicable remedy; absent when the rule only diagnoses."]
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub fix: ::std::option::Option<Fix>,
    pub message: ::std::string::String,
    pub span: Span,
}
impl ::std::convert::From<&Finding> for Finding {
    fn from(value: &Finding) -> Self {
        value.clone()
    }
}
#[doc = "A proposed remedy for a finding (ADR 0019): a safety tier and the ordered edits\nthat realize it. Edits within one fix must not overlap. Optional: a rule that\nonly diagnoses omits it."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"A proposed remedy for a finding (ADR 0019): a safety tier and the ordered edits\\nthat realize it. Edits within one fix must not overlap. Optional: a rule that\\nonly diagnoses omits it.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"edits\","]
#[doc = "    \"safety\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"edits\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/Edit\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"safety\": {"]
#[doc = "      \"$ref\": \"#/$defs/FixSafety\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct Fix {
    pub edits: ::std::vec::Vec<Edit>,
    pub safety: FixSafety,
}
impl ::std::convert::From<&Fix> for Fix {
    fn from(value: &Fix) -> Self {
        value.clone()
    }
}
#[doc = "Fix safety tier (ADR 0019). `safe` is applied by default, `unsafe` only under\nan explicit opt-in flag, and `display` is shown to the author but never applied\nautomatically. Orthogonal to a finding's severity and confidence."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Fix safety tier (ADR 0019). `safe` is applied by default, `unsafe` only under\\nan explicit opt-in flag, and `display` is shown to the author but never applied\\nautomatically. Orthogonal to a finding's severity and confidence.\","]
#[doc = "  \"type\": \"string\","]
#[doc = "  \"enum\": ["]
#[doc = "    \"safe\","]
#[doc = "    \"unsafe\","]
#[doc = "    \"display\""]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum FixSafety {
    #[serde(rename = "safe")]
    Safe,
    #[serde(rename = "unsafe")]
    Unsafe,
    #[serde(rename = "display")]
    Display,
}
impl ::std::convert::From<&Self> for FixSafety {
    fn from(value: &FixSafety) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for FixSafety {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Safe => f.write_str("safe"),
            Self::Unsafe => f.write_str("unsafe"),
            Self::Display => f.write_str("display"),
        }
    }
}
impl ::std::str::FromStr for FixSafety {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "safe" => Ok(Self::Safe),
            "unsafe" => Ok(Self::Unsafe),
            "display" => Ok(Self::Display),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for FixSafety {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for FixSafety {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for FixSafety {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`GraphRequest`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"kinds\","]
#[doc = "    \"scope\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"kinds\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"scope\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct GraphRequest {
    pub kinds: ::std::vec::Vec<::std::string::String>,
    pub scope: ::std::string::String,
}
impl ::std::convert::From<&GraphRequest> for GraphRequest {
    fn from(value: &GraphRequest) -> Self {
        value.clone()
    }
}
#[doc = "One ordered heading with an opaque identity and original UTF-8 envelope."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"One ordered heading with an opaque identity and original UTF-8 envelope.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"id\","]
#[doc = "    \"level\","]
#[doc = "    \"scope\","]
#[doc = "    \"span\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"level\": {"]
#[doc = "      \"type\": \"integer\","]
#[doc = "      \"maximum\": 4294967295.0,"]
#[doc = "      \"minimum\": 1.0"]
#[doc = "    },"]
#[doc = "    \"scope\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"span\": {"]
#[doc = "      \"$ref\": \"#/$defs/Span\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HeadingFact {
    pub id: ::std::string::String,
    pub level: ::std::num::NonZeroU64,
    pub scope: ::std::string::String,
    pub span: Span,
}
impl ::std::convert::From<&HeadingFact> for HeadingFact {
    fn from(value: &HeadingFact) -> Self {
        value.clone()
    }
}
#[doc = "`HeadingFacts`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"complete\","]
#[doc = "    \"headings\","]
#[doc = "    \"identity\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/headings@1\""]
#[doc = "    },"]
#[doc = "    \"complete\": {"]
#[doc = "      \"type\": \"boolean\","]
#[doc = "      \"const\": true"]
#[doc = "    },"]
#[doc = "    \"headings\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/HeadingFact\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"identity\": {"]
#[doc = "      \"description\": \"SHA-256 of the canonical host payload before adding this identity.\","]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"$ref\": \"#/$defs/SourceIdentity\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HeadingFacts {
    pub capability: ::std::string::String,
    pub complete: bool,
    pub headings: ::std::vec::Vec<HeadingFact>,
    #[doc = "SHA-256 of the canonical host payload before adding this identity."]
    pub identity: ::std::string::String,
    pub snapshot: Snapshot,
    pub source: SourceIdentity,
}
impl ::std::convert::From<&HeadingFacts> for HeadingFacts {
    fn from(value: &HeadingFacts) -> Self {
        value.clone()
    }
}
#[doc = "Manifest opt-in: `omnicaliber/fact-inputs@1`. Input names are rule-local."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Manifest opt-in: `omnicaliber/fact-inputs@1`. Input names are rule-local.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Request\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"inputs\","]
#[doc = "    \"operation\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"inputs\": {"]
#[doc = "      \"type\": \"object\","]
#[doc = "      \"additionalProperties\": {"]
#[doc = "        \"anyOf\": ["]
#[doc = "          {"]
#[doc = "            \"$ref\": \"#/$defs/HeadingFacts\""]
#[doc = "          },"]
#[doc = "          {"]
#[doc = "            \"$ref\": \"#/$defs/StructuredFields\""]
#[doc = "          },"]
#[doc = "          {"]
#[doc = "            \"$ref\": \"#/$defs/StructuredRecords\""]
#[doc = "          },"]
#[doc = "          {"]
#[doc = "            \"$ref\": \"#/$defs/CodeComments\""]
#[doc = "          },"]
#[doc = "          {"]
#[doc = "            \"$ref\": \"#/$defs/RelationshipFacts\""]
#[doc = "          },"]
#[doc = "          {"]
#[doc = "            \"$ref\": \"#/$defs/DependencyFacts\""]
#[doc = "          },"]
#[doc = "          {"]
#[doc = "            \"$ref\": \"#/$defs/CodeDiagnostics\""]
#[doc = "          },"]
#[doc = "          {"]
#[doc = "            \"$ref\": \"#/$defs/MappedProse\""]
#[doc = "          }"]
#[doc = "        ]"]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"operation\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"check-inputs@1\""]
#[doc = "    },"]
#[doc = "    \"plan\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InputCheckRequest {
    #[doc = "Exported adapter, rule, or reporter name within the worker."]
    pub export: ::std::string::String,
    pub inputs: ::std::collections::HashMap<::std::string::String, InputCheckRequestInputsValue>,
    pub operation: InputCheckRequestOperation,
    #[doc = "Caller-supplied options, validated against the export's own schema."]
    pub options: RecordUnknown,
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub plan: ::std::option::Option<::std::string::String>,
    #[doc = "Protocol version; always 1 for this schema."]
    pub protocol: i64,
}
impl ::std::convert::From<&InputCheckRequest> for InputCheckRequest {
    fn from(value: &InputCheckRequest) -> Self {
        value.clone()
    }
}
#[doc = "`InputCheckRequestInputsValue`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"anyOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/HeadingFacts\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/StructuredFields\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/StructuredRecords\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/CodeComments\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/RelationshipFacts\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/DependencyFacts\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/CodeDiagnostics\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/MappedProse\""]
#[doc = "    }"]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum InputCheckRequestInputsValue {
    HeadingFacts(HeadingFacts),
    StructuredFields(StructuredFields),
    StructuredRecords(StructuredRecords),
    CodeComments(CodeComments),
    RelationshipFacts(RelationshipFacts),
    DependencyFacts(DependencyFacts),
    CodeDiagnostics(CodeDiagnostics),
    MappedProse(MappedProse),
}
impl ::std::convert::From<&Self> for InputCheckRequestInputsValue {
    fn from(value: &InputCheckRequestInputsValue) -> Self {
        value.clone()
    }
}
impl ::std::convert::From<HeadingFacts> for InputCheckRequestInputsValue {
    fn from(value: HeadingFacts) -> Self {
        Self::HeadingFacts(value)
    }
}
impl ::std::convert::From<StructuredFields> for InputCheckRequestInputsValue {
    fn from(value: StructuredFields) -> Self {
        Self::StructuredFields(value)
    }
}
impl ::std::convert::From<StructuredRecords> for InputCheckRequestInputsValue {
    fn from(value: StructuredRecords) -> Self {
        Self::StructuredRecords(value)
    }
}
impl ::std::convert::From<CodeComments> for InputCheckRequestInputsValue {
    fn from(value: CodeComments) -> Self {
        Self::CodeComments(value)
    }
}
impl ::std::convert::From<RelationshipFacts> for InputCheckRequestInputsValue {
    fn from(value: RelationshipFacts) -> Self {
        Self::RelationshipFacts(value)
    }
}
impl ::std::convert::From<DependencyFacts> for InputCheckRequestInputsValue {
    fn from(value: DependencyFacts) -> Self {
        Self::DependencyFacts(value)
    }
}
impl ::std::convert::From<CodeDiagnostics> for InputCheckRequestInputsValue {
    fn from(value: CodeDiagnostics) -> Self {
        Self::CodeDiagnostics(value)
    }
}
impl ::std::convert::From<MappedProse> for InputCheckRequestInputsValue {
    fn from(value: MappedProse) -> Self {
        Self::MappedProse(value)
    }
}
#[doc = "`InputCheckRequestOperation`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"string\","]
#[doc = "  \"enum\": ["]
#[doc = "    \"check-inputs@1\""]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum InputCheckRequestOperation {
    #[serde(rename = "check-inputs@1")]
    CheckInputs1,
}
impl ::std::convert::From<&Self> for InputCheckRequestOperation {
    fn from(value: &InputCheckRequestOperation) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for InputCheckRequestOperation {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::CheckInputs1 => f.write_str("check-inputs@1"),
        }
    }
}
impl ::std::str::FromStr for InputCheckRequestOperation {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "check-inputs@1" => Ok(Self::CheckInputs1),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for InputCheckRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for InputCheckRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for InputCheckRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`InputCheckResponse`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Response\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"result\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"result\": {"]
#[doc = "      \"$ref\": \"#/$defs/InputsChecked\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InputCheckResponse {
    pub id: ::std::string::String,
    pub protocol: i64,
    pub result: InputsChecked,
    pub version: ::std::string::String,
}
impl ::std::convert::From<&InputCheckResponse> for InputCheckResponse {
    fn from(value: &InputCheckResponse) -> Self {
        value.clone()
    }
}
#[doc = "`InputFinding`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"facts\","]
#[doc = "    \"message\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"facts\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/InputReference\""]
#[doc = "      },"]
#[doc = "      \"minItems\": 1"]
#[doc = "    },"]
#[doc = "    \"message\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InputFinding {
    pub facts: ::std::vec::Vec<InputReference>,
    pub message: ::std::string::String,
}
impl ::std::convert::From<&InputFinding> for InputFinding {
    fn from(value: &InputFinding) -> Self {
        value.clone()
    }
}
#[doc = "Echo every supplied projection, including for zero findings."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Echo every supplied projection, including for zero findings.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"identity\","]
#[doc = "    \"snapshot\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"anyOf\": ["]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"omnicaliber/code-diagnostics@1\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"omnicaliber/code-dependencies@1\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"omnicaliber/structured-records@1\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"omnicaliber/mapped-prose@1\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"omnicaliber/relationships@1\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"omnicaliber/headings@1\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"omnicaliber/structured-fields@1\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"omnicaliber/code-comments@1\""]
#[doc = "        }"]
#[doc = "      ]"]
#[doc = "    },"]
#[doc = "    \"identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InputIdentity {
    pub capability: InputIdentityCapability,
    pub identity: ::std::string::String,
    pub snapshot: Snapshot,
}
impl ::std::convert::From<&InputIdentity> for InputIdentity {
    fn from(value: &InputIdentity) -> Self {
        value.clone()
    }
}
#[doc = "`InputIdentityCapability`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"anyOf\": ["]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/code-diagnostics@1\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/code-dependencies@1\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/structured-records@1\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/mapped-prose@1\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/relationships@1\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/headings@1\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/structured-fields@1\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/code-comments@1\""]
#[doc = "    }"]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum InputIdentityCapability {
    #[serde(rename = "omnicaliber/code-diagnostics@1")]
    OmnicaliberCodeDiagnostics1,
    #[serde(rename = "omnicaliber/code-dependencies@1")]
    OmnicaliberCodeDependencies1,
    #[serde(rename = "omnicaliber/structured-records@1")]
    OmnicaliberStructuredRecords1,
    #[serde(rename = "omnicaliber/mapped-prose@1")]
    OmnicaliberMappedProse1,
    #[serde(rename = "omnicaliber/relationships@1")]
    OmnicaliberRelationships1,
    #[serde(rename = "omnicaliber/headings@1")]
    OmnicaliberHeadings1,
    #[serde(rename = "omnicaliber/structured-fields@1")]
    OmnicaliberStructuredFields1,
    #[serde(rename = "omnicaliber/code-comments@1")]
    OmnicaliberCodeComments1,
}
impl ::std::convert::From<&Self> for InputIdentityCapability {
    fn from(value: &InputIdentityCapability) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for InputIdentityCapability {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::OmnicaliberCodeDiagnostics1 => f.write_str("omnicaliber/code-diagnostics@1"),
            Self::OmnicaliberCodeDependencies1 => f.write_str("omnicaliber/code-dependencies@1"),
            Self::OmnicaliberStructuredRecords1 => f.write_str("omnicaliber/structured-records@1"),
            Self::OmnicaliberMappedProse1 => f.write_str("omnicaliber/mapped-prose@1"),
            Self::OmnicaliberRelationships1 => f.write_str("omnicaliber/relationships@1"),
            Self::OmnicaliberHeadings1 => f.write_str("omnicaliber/headings@1"),
            Self::OmnicaliberStructuredFields1 => f.write_str("omnicaliber/structured-fields@1"),
            Self::OmnicaliberCodeComments1 => f.write_str("omnicaliber/code-comments@1"),
        }
    }
}
impl ::std::str::FromStr for InputIdentityCapability {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "omnicaliber/code-diagnostics@1" => Ok(Self::OmnicaliberCodeDiagnostics1),
            "omnicaliber/code-dependencies@1" => Ok(Self::OmnicaliberCodeDependencies1),
            "omnicaliber/structured-records@1" => Ok(Self::OmnicaliberStructuredRecords1),
            "omnicaliber/mapped-prose@1" => Ok(Self::OmnicaliberMappedProse1),
            "omnicaliber/relationships@1" => Ok(Self::OmnicaliberRelationships1),
            "omnicaliber/headings@1" => Ok(Self::OmnicaliberHeadings1),
            "omnicaliber/structured-fields@1" => Ok(Self::OmnicaliberStructuredFields1),
            "omnicaliber/code-comments@1" => Ok(Self::OmnicaliberCodeComments1),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for InputIdentityCapability {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for InputIdentityCapability {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for InputIdentityCapability {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`InputPlanRequest`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Request\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"capabilities\","]
#[doc = "    \"limits\","]
#[doc = "    \"operation\","]
#[doc = "    \"request_identity\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"sources\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capabilities\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/FactCapability\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"limits\": {"]
#[doc = "      \"$ref\": \"#/$defs/PlanLimits\""]
#[doc = "    },"]
#[doc = "    \"operation\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"plan-inputs@1\""]
#[doc = "    },"]
#[doc = "    \"request_identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"sources\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordAvailableSource\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InputPlanRequest {
    pub capabilities: ::std::vec::Vec<FactCapability>,
    #[doc = "Exported adapter, rule, or reporter name within the worker."]
    pub export: ::std::string::String,
    pub limits: PlanLimits,
    pub operation: InputPlanRequestOperation,
    #[doc = "Caller-supplied options, validated against the export's own schema."]
    pub options: RecordUnknown,
    #[doc = "Protocol version; always 1 for this schema."]
    pub protocol: i64,
    pub request_identity: ::std::string::String,
    pub snapshot: Snapshot,
    pub sources: RecordAvailableSource,
}
impl ::std::convert::From<&InputPlanRequest> for InputPlanRequest {
    fn from(value: &InputPlanRequest) -> Self {
        value.clone()
    }
}
#[doc = "`InputPlanRequestOperation`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"string\","]
#[doc = "  \"enum\": ["]
#[doc = "    \"plan-inputs@1\""]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum InputPlanRequestOperation {
    #[serde(rename = "plan-inputs@1")]
    PlanInputs1,
}
impl ::std::convert::From<&Self> for InputPlanRequestOperation {
    fn from(value: &InputPlanRequestOperation) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for InputPlanRequestOperation {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::PlanInputs1 => f.write_str("plan-inputs@1"),
        }
    }
}
impl ::std::str::FromStr for InputPlanRequestOperation {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "plan-inputs@1" => Ok(Self::PlanInputs1),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for InputPlanRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for InputPlanRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for InputPlanRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`InputPlanResponse`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Response\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"result\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"result\": {"]
#[doc = "      \"$ref\": \"#/$defs/InputsPlanned\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct InputPlanResponse {
    pub id: ::std::string::String,
    pub protocol: i64,
    pub result: InputsPlanned,
    pub version: ::std::string::String,
}
impl ::std::convert::From<&InputPlanResponse> for InputPlanResponse {
    fn from(value: &InputPlanResponse) -> Self {
        value.clone()
    }
}
#[doc = "`InputReference`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"fact\","]
#[doc = "    \"identity\","]
#[doc = "    \"input\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"fact\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"input\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"span\": {"]
#[doc = "      \"$ref\": \"#/$defs/Span\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InputReference {
    pub fact: ::std::string::String,
    pub identity: ::std::string::String,
    pub input: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub span: ::std::option::Option<Span>,
}
impl ::std::convert::From<&InputReference> for InputReference {
    fn from(value: &InputReference) -> Self {
        value.clone()
    }
}
#[doc = "`InputsChecked`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"findings\","]
#[doc = "    \"inputs\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"errors\": {"]
#[doc = "      \"description\": \"Evaluation failures make the rule incomplete without discarding valid findings.\","]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"findings\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/InputFinding\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"inputs\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordInputIdentity\""]
#[doc = "    },"]
#[doc = "    \"outcomes\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/TargetOutcome\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"plan\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InputsChecked {
    #[doc = "Evaluation failures make the rule incomplete without discarding valid findings."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub errors: ::std::vec::Vec<::std::string::String>,
    pub findings: ::std::vec::Vec<InputFinding>,
    pub inputs: RecordInputIdentity,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub outcomes: ::std::vec::Vec<TargetOutcome>,
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub plan: ::std::option::Option<::std::string::String>,
}
impl ::std::convert::From<&InputsChecked> for InputsChecked {
    fn from(value: &InputsChecked) -> Self {
        value.clone()
    }
}
#[doc = "`InputsPlanned`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"request_identity\","]
#[doc = "    \"requests\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"request_identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"requests\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/PlannedInput\""]
#[doc = "      },"]
#[doc = "      \"maxItems\": 32,"]
#[doc = "      \"minItems\": 1"]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InputsPlanned {
    pub request_identity: ::std::string::String,
    pub requests: ::std::vec::Vec<PlannedInput>,
}
impl ::std::convert::From<&InputsPlanned> for InputsPlanned {
    fn from(value: &InputsPlanned) -> Self {
        value.clone()
    }
}
#[doc = "`MappedProse`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"complete\","]
#[doc = "    \"extraction\","]
#[doc = "    \"format\","]
#[doc = "    \"identity\","]
#[doc = "    \"outcomes\","]
#[doc = "    \"provider\","]
#[doc = "    \"representation\","]
#[doc = "    \"segments\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/mapped-prose@1\""]
#[doc = "    },"]
#[doc = "    \"complete\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"extraction\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordUnknown\""]
#[doc = "    },"]
#[doc = "    \"format\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"outcomes\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/ExtractionOutcome\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"provider\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"representation\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"segments\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/ProseSegment\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"$ref\": \"#/$defs/SourceIdentity\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MappedProse {
    pub capability: ::std::string::String,
    pub complete: bool,
    pub extraction: RecordUnknown,
    pub format: ::std::string::String,
    pub identity: ::std::string::String,
    pub outcomes: ::std::vec::Vec<ExtractionOutcome>,
    pub provider: ::std::string::String,
    pub representation: Snapshot,
    pub segments: ::std::vec::Vec<ProseSegment>,
    pub snapshot: Snapshot,
    pub source: SourceIdentity,
}
impl ::std::convert::From<&MappedProse> for MappedProse {
    fn from(value: &MappedProse) -> Self {
        value.clone()
    }
}
#[doc = "A decoded prose fragment mapped back to original source bytes."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"A decoded prose fragment mapped back to original source bytes.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"span\","]
#[doc = "    \"text\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"span\": {"]
#[doc = "      \"$ref\": \"#/$defs/Span\""]
#[doc = "    },"]
#[doc = "    \"text\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MappedText {
    pub span: Span,
    pub text: ::std::string::String,
}
impl ::std::convert::From<&MappedText> for MappedText {
    fn from(value: &MappedText) -> Self {
        value.clone()
    }
}
#[doc = "`MissingValue`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"kind\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"kind\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"missing\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MissingValue {
    pub kind: ::std::string::String,
}
impl ::std::convert::From<&MissingValue> for MissingValue {
    fn from(value: &MissingValue) -> Self {
        value.clone()
    }
}
#[doc = "`NullValue`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"kind\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"kind\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"null\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NullValue {
    pub kind: ::std::string::String,
}
impl ::std::convert::From<&NullValue> for NullValue {
    fn from(value: &NullValue) -> Self {
        value.clone()
    }
}
#[doc = "`PlanLimits`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"fields\","]
#[doc = "    \"inputs\","]
#[doc = "    \"name_bytes\","]
#[doc = "    \"selector_bytes\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"fields\": {"]
#[doc = "      \"type\": \"integer\""]
#[doc = "    },"]
#[doc = "    \"inputs\": {"]
#[doc = "      \"type\": \"integer\""]
#[doc = "    },"]
#[doc = "    \"name_bytes\": {"]
#[doc = "      \"type\": \"integer\""]
#[doc = "    },"]
#[doc = "    \"selector_bytes\": {"]
#[doc = "      \"type\": \"integer\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PlanLimits {
    pub fields: i64,
    pub inputs: i64,
    pub name_bytes: i64,
    pub selector_bytes: i64,
}
impl ::std::convert::From<&PlanLimits> for PlanLimits {
    fn from(value: &PlanLimits) -> Self {
        value.clone()
    }
}
#[doc = "`PlannedInput`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"fields\","]
#[doc = "    \"name\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"fields\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordString\""]
#[doc = "    },"]
#[doc = "    \"graph\": {"]
#[doc = "      \"$ref\": \"#/$defs/GraphRequest\""]
#[doc = "    },"]
#[doc = "    \"name\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"records\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlannedInput {
    pub capability: ::std::string::String,
    pub fields: RecordString,
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub graph: ::std::option::Option<GraphRequest>,
    pub name: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub records: ::std::option::Option<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub source: ::std::option::Option<::std::string::String>,
}
impl ::std::convert::From<&PlannedInput> for PlannedInput {
    fn from(value: &PlannedInput) -> Self {
        value.clone()
    }
}
#[doc = "One selected record; aliases refer to scalar IDs in the projection."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"One selected record; aliases refer to scalar IDs in the projection.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"errors\","]
#[doc = "    \"fields\","]
#[doc = "    \"id\","]
#[doc = "    \"pointer\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"errors\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"fields\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordString\""]
#[doc = "    },"]
#[doc = "    \"id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"pointer\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProjectedRecord {
    pub errors: ::std::vec::Vec<::std::string::String>,
    pub fields: RecordString,
    pub id: ::std::string::String,
    pub pointer: ::std::string::String,
}
impl ::std::convert::From<&ProjectedRecord> for ProjectedRecord {
    fn from(value: &ProjectedRecord) -> Self {
        value.clone()
    }
}
#[doc = "Decoded prose handed to a rule, with its precomputed word count."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Decoded prose handed to a rule, with its precomputed word count.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"text\","]
#[doc = "    \"words\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"text\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"words\": {"]
#[doc = "      \"description\": \"Word count of the decoded prose.\","]
#[doc = "      \"type\": \"integer\","]
#[doc = "      \"minimum\": 0.0"]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Prose {
    pub text: ::std::string::String,
    #[doc = "Word count of the decoded prose."]
    pub words: u64,
}
impl ::std::convert::From<&Prose> for Prose {
    fn from(value: &Prose) -> Self {
        value.clone()
    }
}
#[doc = "`ProseSegment`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"id\","]
#[doc = "    \"span\","]
#[doc = "    \"text\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"confidence\": {"]
#[doc = "      \"type\": \"number\""]
#[doc = "    },"]
#[doc = "    \"id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"span\": {"]
#[doc = "      \"$ref\": \"#/$defs/Span\""]
#[doc = "    },"]
#[doc = "    \"text\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProseSegment {
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub confidence: ::std::option::Option<f64>,
    pub id: ::std::string::String,
    pub span: Span,
    pub text: ::std::string::String,
}
impl ::std::convert::From<&ProseSegment> for ProseSegment {
    fn from(value: &ProseSegment) -> Self {
        value.clone()
    }
}
#[doc = "`RecordAvailableSource`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"additionalProperties\": {"]
#[doc = "    \"$ref\": \"#/$defs/AvailableSource\""]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct RecordAvailableSource(
    pub ::std::collections::HashMap<::std::string::String, AvailableSource>,
);
impl ::std::ops::Deref for RecordAvailableSource {
    type Target = ::std::collections::HashMap<::std::string::String, AvailableSource>;
    fn deref(&self) -> &::std::collections::HashMap<::std::string::String, AvailableSource> {
        &self.0
    }
}
impl ::std::convert::From<RecordAvailableSource>
    for ::std::collections::HashMap<::std::string::String, AvailableSource>
{
    fn from(value: RecordAvailableSource) -> Self {
        value.0
    }
}
impl ::std::convert::From<&RecordAvailableSource> for RecordAvailableSource {
    fn from(value: &RecordAvailableSource) -> Self {
        value.clone()
    }
}
impl ::std::convert::From<::std::collections::HashMap<::std::string::String, AvailableSource>>
    for RecordAvailableSource
{
    fn from(value: ::std::collections::HashMap<::std::string::String, AvailableSource>) -> Self {
        Self(value)
    }
}
#[doc = "`RecordDependencySource`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"additionalProperties\": {"]
#[doc = "    \"$ref\": \"#/$defs/DependencySource\""]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct RecordDependencySource(
    pub ::std::collections::HashMap<::std::string::String, DependencySource>,
);
impl ::std::ops::Deref for RecordDependencySource {
    type Target = ::std::collections::HashMap<::std::string::String, DependencySource>;
    fn deref(&self) -> &::std::collections::HashMap<::std::string::String, DependencySource> {
        &self.0
    }
}
impl ::std::convert::From<RecordDependencySource>
    for ::std::collections::HashMap<::std::string::String, DependencySource>
{
    fn from(value: RecordDependencySource) -> Self {
        value.0
    }
}
impl ::std::convert::From<&RecordDependencySource> for RecordDependencySource {
    fn from(value: &RecordDependencySource) -> Self {
        value.clone()
    }
}
impl ::std::convert::From<::std::collections::HashMap<::std::string::String, DependencySource>>
    for RecordDependencySource
{
    fn from(value: ::std::collections::HashMap<::std::string::String, DependencySource>) -> Self {
        Self(value)
    }
}
#[doc = "`RecordFloat64`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"additionalProperties\": {"]
#[doc = "    \"type\": \"number\""]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct RecordFloat64(pub ::std::collections::HashMap<::std::string::String, f64>);
impl ::std::ops::Deref for RecordFloat64 {
    type Target = ::std::collections::HashMap<::std::string::String, f64>;
    fn deref(&self) -> &::std::collections::HashMap<::std::string::String, f64> {
        &self.0
    }
}
impl ::std::convert::From<RecordFloat64>
    for ::std::collections::HashMap<::std::string::String, f64>
{
    fn from(value: RecordFloat64) -> Self {
        value.0
    }
}
impl ::std::convert::From<&RecordFloat64> for RecordFloat64 {
    fn from(value: &RecordFloat64) -> Self {
        value.clone()
    }
}
impl ::std::convert::From<::std::collections::HashMap<::std::string::String, f64>>
    for RecordFloat64
{
    fn from(value: ::std::collections::HashMap<::std::string::String, f64>) -> Self {
        Self(value)
    }
}
#[doc = "`RecordInputIdentity`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"additionalProperties\": {"]
#[doc = "    \"$ref\": \"#/$defs/InputIdentity\""]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct RecordInputIdentity(
    pub ::std::collections::HashMap<::std::string::String, InputIdentity>,
);
impl ::std::ops::Deref for RecordInputIdentity {
    type Target = ::std::collections::HashMap<::std::string::String, InputIdentity>;
    fn deref(&self) -> &::std::collections::HashMap<::std::string::String, InputIdentity> {
        &self.0
    }
}
impl ::std::convert::From<RecordInputIdentity>
    for ::std::collections::HashMap<::std::string::String, InputIdentity>
{
    fn from(value: RecordInputIdentity) -> Self {
        value.0
    }
}
impl ::std::convert::From<&RecordInputIdentity> for RecordInputIdentity {
    fn from(value: &RecordInputIdentity) -> Self {
        value.clone()
    }
}
impl ::std::convert::From<::std::collections::HashMap<::std::string::String, InputIdentity>>
    for RecordInputIdentity
{
    fn from(value: ::std::collections::HashMap<::std::string::String, InputIdentity>) -> Self {
        Self(value)
    }
}
#[doc = "`RecordRelationshipDeclaration`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"additionalProperties\": {"]
#[doc = "    \"$ref\": \"#/$defs/RelationshipDeclaration\""]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct RecordRelationshipDeclaration(
    pub ::std::collections::HashMap<::std::string::String, RelationshipDeclaration>,
);
impl ::std::ops::Deref for RecordRelationshipDeclaration {
    type Target = ::std::collections::HashMap<::std::string::String, RelationshipDeclaration>;
    fn deref(
        &self,
    ) -> &::std::collections::HashMap<::std::string::String, RelationshipDeclaration> {
        &self.0
    }
}
impl ::std::convert::From<RecordRelationshipDeclaration>
    for ::std::collections::HashMap<::std::string::String, RelationshipDeclaration>
{
    fn from(value: RecordRelationshipDeclaration) -> Self {
        value.0
    }
}
impl ::std::convert::From<&RecordRelationshipDeclaration> for RecordRelationshipDeclaration {
    fn from(value: &RecordRelationshipDeclaration) -> Self {
        value.clone()
    }
}
impl
    ::std::convert::From<
        ::std::collections::HashMap<::std::string::String, RelationshipDeclaration>,
    > for RecordRelationshipDeclaration
{
    fn from(
        value: ::std::collections::HashMap<::std::string::String, RelationshipDeclaration>,
    ) -> Self {
        Self(value)
    }
}
#[doc = "`RecordString`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"additionalProperties\": {"]
#[doc = "    \"type\": \"string\""]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct RecordString(
    pub ::std::collections::HashMap<::std::string::String, ::std::string::String>,
);
impl ::std::ops::Deref for RecordString {
    type Target = ::std::collections::HashMap<::std::string::String, ::std::string::String>;
    fn deref(&self) -> &::std::collections::HashMap<::std::string::String, ::std::string::String> {
        &self.0
    }
}
impl ::std::convert::From<RecordString>
    for ::std::collections::HashMap<::std::string::String, ::std::string::String>
{
    fn from(value: RecordString) -> Self {
        value.0
    }
}
impl ::std::convert::From<&RecordString> for RecordString {
    fn from(value: &RecordString) -> Self {
        value.clone()
    }
}
impl ::std::convert::From<::std::collections::HashMap<::std::string::String, ::std::string::String>>
    for RecordString
{
    fn from(
        value: ::std::collections::HashMap<::std::string::String, ::std::string::String>,
    ) -> Self {
        Self(value)
    }
}
#[doc = "`RecordUnknown`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"additionalProperties\": {}"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct RecordUnknown(pub ::serde_json::Map<::std::string::String, ::serde_json::Value>);
impl ::std::ops::Deref for RecordUnknown {
    type Target = ::serde_json::Map<::std::string::String, ::serde_json::Value>;
    fn deref(&self) -> &::serde_json::Map<::std::string::String, ::serde_json::Value> {
        &self.0
    }
}
impl ::std::convert::From<RecordUnknown>
    for ::serde_json::Map<::std::string::String, ::serde_json::Value>
{
    fn from(value: RecordUnknown) -> Self {
        value.0
    }
}
impl ::std::convert::From<&RecordUnknown> for RecordUnknown {
    fn from(value: &RecordUnknown) -> Self {
        value.clone()
    }
}
impl ::std::convert::From<::serde_json::Map<::std::string::String, ::serde_json::Value>>
    for RecordUnknown
{
    fn from(value: ::serde_json::Map<::std::string::String, ::serde_json::Value>) -> Self {
        Self(value)
    }
}
#[doc = "`RelationshipDeclaration`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"assertion_shape\","]
#[doc = "    \"attributes_schema\","]
#[doc = "    \"coverage_contract\","]
#[doc = "    \"kind\","]
#[doc = "    \"owner\","]
#[doc = "    \"revision\","]
#[doc = "    \"source_role\","]
#[doc = "    \"target_role\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"assertion_shape\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"attributes_schema\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordUnknown\""]
#[doc = "    },"]
#[doc = "    \"coverage_contract\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"kind\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"owner\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"revision\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"source_role\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"target_role\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RelationshipDeclaration {
    pub assertion_shape: ::std::string::String,
    pub attributes_schema: RecordUnknown,
    pub coverage_contract: ::std::string::String,
    pub kind: ::std::string::String,
    pub owner: ::std::string::String,
    pub revision: ::std::string::String,
    pub source_role: ::std::string::String,
    pub target_role: ::std::string::String,
}
impl ::std::convert::From<&RelationshipDeclaration> for RelationshipDeclaration {
    fn from(value: &RelationshipDeclaration) -> Self {
        value.clone()
    }
}
#[doc = "`RelationshipEdge`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"evidence\","]
#[doc = "    \"kind\","]
#[doc = "    \"source\","]
#[doc = "    \"target\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"evidence\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"kind\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"target\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RelationshipEdge {
    pub evidence: ::std::string::String,
    pub kind: ::std::string::String,
    pub source: ::std::string::String,
    pub target: ::std::string::String,
}
impl ::std::convert::From<&RelationshipEdge> for RelationshipEdge {
    fn from(value: &RelationshipEdge) -> Self {
        value.clone()
    }
}
#[doc = "`RelationshipFacts`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"complete\","]
#[doc = "    \"declarations\","]
#[doc = "    \"edges\","]
#[doc = "    \"identity\","]
#[doc = "    \"nodes\","]
#[doc = "    \"outcomes\","]
#[doc = "    \"scope\","]
#[doc = "    \"selection\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/relationships@1\""]
#[doc = "    },"]
#[doc = "    \"complete\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"declarations\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordRelationshipDeclaration\""]
#[doc = "    },"]
#[doc = "    \"edges\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/RelationshipEdge\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"nodes\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/RelationshipNode\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"outcomes\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/ExtractionOutcome\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"scope\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"selection\": {"]
#[doc = "      \"$ref\": \"#/$defs/GraphRequest\""]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"$ref\": \"#/$defs/SourceIdentity\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RelationshipFacts {
    pub capability: ::std::string::String,
    pub complete: bool,
    pub declarations: RecordRelationshipDeclaration,
    pub edges: ::std::vec::Vec<RelationshipEdge>,
    pub identity: ::std::string::String,
    pub nodes: ::std::vec::Vec<RelationshipNode>,
    pub outcomes: ::std::vec::Vec<ExtractionOutcome>,
    pub scope: ::std::string::String,
    pub selection: GraphRequest,
    pub snapshot: Snapshot,
    pub source: SourceIdentity,
}
impl ::std::convert::From<&RelationshipFacts> for RelationshipFacts {
    fn from(value: &RelationshipFacts) -> Self {
        value.clone()
    }
}
#[doc = "`RelationshipNode`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"absence_complete\","]
#[doc = "    \"attributes\","]
#[doc = "    \"evidence\","]
#[doc = "    \"id\","]
#[doc = "    \"role\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"absence_complete\": {"]
#[doc = "      \"type\": \"boolean\""]
#[doc = "    },"]
#[doc = "    \"attributes\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordUnknown\""]
#[doc = "    },"]
#[doc = "    \"evidence\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"role\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RelationshipNode {
    pub absence_complete: bool,
    pub attributes: RecordUnknown,
    pub evidence: ::std::string::String,
    pub id: ::std::string::String,
    pub role: ::std::string::String,
}
impl ::std::convert::From<&RelationshipNode> for RelationshipNode {
    fn from(value: &RelationshipNode) -> Self {
        value.clone()
    }
}
#[doc = "Render a completed run report. The report payload is opaque in protocol 1."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Render a completed run report. The report payload is opaque in protocol 1.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Request\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"operation\","]
#[doc = "    \"report\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"operation\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"report\""]
#[doc = "    },"]
#[doc = "    \"report\": {"]
#[doc = "      \"$ref\": \"#/$defs/RecordUnknown\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ReportRequest {
    #[doc = "Exported adapter, rule, or reporter name within the worker."]
    pub export: ::std::string::String,
    pub operation: ReportRequestOperation,
    #[doc = "Caller-supplied options, validated against the export's own schema."]
    pub options: RecordUnknown,
    #[doc = "Protocol version; always 1 for this schema."]
    pub protocol: i64,
    pub report: RecordUnknown,
}
impl ::std::convert::From<&ReportRequest> for ReportRequest {
    fn from(value: &ReportRequest) -> Self {
        value.clone()
    }
}
#[doc = "`ReportRequestOperation`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"string\","]
#[doc = "  \"enum\": ["]
#[doc = "    \"report\""]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum ReportRequestOperation {
    #[serde(rename = "report")]
    Report,
}
impl ::std::convert::From<&Self> for ReportRequestOperation {
    fn from(value: &ReportRequestOperation) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for ReportRequestOperation {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Report => f.write_str("report"),
        }
    }
}
impl ::std::str::FromStr for ReportRequestOperation {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "report" => Ok(Self::Report),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ReportRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for ReportRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ReportRequestOperation {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ReportResponse`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"allOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/Response\""]
#[doc = "    }"]
#[doc = "  ],"]
#[doc = "  \"required\": ["]
#[doc = "    \"result\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"result\": {"]
#[doc = "      \"$ref\": \"#/$defs/ReportResult\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ReportResponse {
    pub id: ::std::string::String,
    pub protocol: i64,
    pub result: ReportResult,
    pub version: ::std::string::String,
}
impl ::std::convert::From<&ReportResponse> for ReportResponse {
    fn from(value: &ReportResponse) -> Self {
        value.clone()
    }
}
#[doc = "`report` result: the rendered report text."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"`report` result: the rendered report text.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"text\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"text\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ReportResult {
    pub text: ::std::string::String,
}
impl ::std::convert::From<&ReportResult> for ReportResult {
    fn from(value: &ReportResult) -> Self {
        value.clone()
    }
}
#[doc = "Common request envelope; `operation` discriminates the concrete request."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Common request envelope; `operation` discriminates the concrete request.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"export\","]
#[doc = "    \"operation\","]
#[doc = "    \"options\","]
#[doc = "    \"protocol\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"export\": {"]
#[doc = "      \"description\": \"Exported adapter, rule, or reporter name within the worker.\","]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"operation\": {"]
#[doc = "      \"description\": \"Discriminator property for Request.\","]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"options\": {"]
#[doc = "      \"description\": \"Caller-supplied options, validated against the export's own schema.\","]
#[doc = "      \"$ref\": \"#/$defs/RecordUnknown\""]
#[doc = "    },"]
#[doc = "    \"protocol\": {"]
#[doc = "      \"description\": \"Protocol version; always 1 for this schema.\","]
#[doc = "      \"type\": \"integer\","]
#[doc = "      \"const\": 1"]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct Request {
    #[doc = "Exported adapter, rule, or reporter name within the worker."]
    pub export: ::std::string::String,
    #[doc = "Discriminator property for Request."]
    pub operation: ::std::string::String,
    #[doc = "Caller-supplied options, validated against the export's own schema."]
    pub options: RecordUnknown,
    #[doc = "Protocol version; always 1 for this schema."]
    pub protocol: i64,
}
impl ::std::convert::From<&Request> for Request {
    fn from(value: &Request) -> Self {
        value.clone()
    }
}
#[doc = "Common response envelope. `id` and `version` must match the worker manifest.\nA response carries either a `result` or an `error`."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Common response envelope. `id` and `version` must match the worker manifest.\\nA response carries either a `result` or an `error`.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"id\","]
#[doc = "    \"protocol\","]
#[doc = "    \"version\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"protocol\": {"]
#[doc = "      \"type\": \"integer\","]
#[doc = "      \"const\": 1"]
#[doc = "    },"]
#[doc = "    \"version\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct Response {
    pub id: ::std::string::String,
    pub protocol: i64,
    pub version: ::std::string::String,
}
impl ::std::convert::From<&Response> for Response {
    fn from(value: &Response) -> Self {
        value.clone()
    }
}
#[doc = "A requested scalar; absence has no invented source location."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"A requested scalar; absence has no invented source location.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"id\","]
#[doc = "    \"selector\","]
#[doc = "    \"value\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"id\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"location\": {"]
#[doc = "      \"$ref\": \"#/$defs/FieldLocation\""]
#[doc = "    },"]
#[doc = "    \"selector\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"value\": {"]
#[doc = "      \"anyOf\": ["]
#[doc = "        {"]
#[doc = "          \"$ref\": \"#/$defs/StringValue\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"$ref\": \"#/$defs/DecimalValue\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"$ref\": \"#/$defs/BooleanValue\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"$ref\": \"#/$defs/NullValue\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"$ref\": \"#/$defs/MissingValue\""]
#[doc = "        }"]
#[doc = "      ]"]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ScalarField {
    pub id: ::std::string::String,
    #[serde(default, skip_serializing_if = "::std::option::Option::is_none")]
    pub location: ::std::option::Option<FieldLocation>,
    pub selector: ::std::string::String,
    pub value: ScalarFieldValue,
}
impl ::std::convert::From<&ScalarField> for ScalarField {
    fn from(value: &ScalarField) -> Self {
        value.clone()
    }
}
#[doc = "`ScalarFieldValue`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"anyOf\": ["]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/StringValue\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/DecimalValue\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/BooleanValue\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/NullValue\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"$ref\": \"#/$defs/MissingValue\""]
#[doc = "    }"]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum ScalarFieldValue {
    StringValue(StringValue),
    DecimalValue(DecimalValue),
    BooleanValue(BooleanValue),
    NullValue(NullValue),
    MissingValue(MissingValue),
}
impl ::std::convert::From<&Self> for ScalarFieldValue {
    fn from(value: &ScalarFieldValue) -> Self {
        value.clone()
    }
}
impl ::std::convert::From<StringValue> for ScalarFieldValue {
    fn from(value: StringValue) -> Self {
        Self::StringValue(value)
    }
}
impl ::std::convert::From<DecimalValue> for ScalarFieldValue {
    fn from(value: DecimalValue) -> Self {
        Self::DecimalValue(value)
    }
}
impl ::std::convert::From<BooleanValue> for ScalarFieldValue {
    fn from(value: BooleanValue) -> Self {
        Self::BooleanValue(value)
    }
}
impl ::std::convert::From<NullValue> for ScalarFieldValue {
    fn from(value: NullValue) -> Self {
        Self::NullValue(value)
    }
}
impl ::std::convert::From<MissingValue> for ScalarFieldValue {
    fn from(value: MissingValue) -> Self {
        Self::MissingValue(value)
    }
}
#[doc = "Content identity of exact original bytes, independent of path."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Content identity of exact original bytes, independent of path.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"byte_length\","]
#[doc = "    \"digest\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"byte_length\": {"]
#[doc = "      \"description\": \"Length of the captured bytes.\","]
#[doc = "      \"type\": \"integer\","]
#[doc = "      \"minimum\": 0.0"]
#[doc = "    },"]
#[doc = "    \"digest\": {"]
#[doc = "      \"description\": \"Lowercase hex SHA-256 of the captured bytes.\","]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    #[doc = "Length of the captured bytes."]
    pub byte_length: u64,
    #[doc = "Lowercase hex SHA-256 of the captured bytes."]
    pub digest: ::std::string::String,
}
impl ::std::convert::From<&Snapshot> for Snapshot {
    fn from(value: &Snapshot) -> Self {
        value.clone()
    }
}
#[doc = "Complete heading extraction under the native adapter eligibility contract."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Complete heading extraction under the native adapter eligibility contract.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"path\","]
#[doc = "    \"role\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"path\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"role\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct SourceIdentity {
    pub path: ::std::string::String,
    pub role: ::std::string::String,
}
impl ::std::convert::From<&SourceIdentity> for SourceIdentity {
    fn from(value: &SourceIdentity) -> Self {
        value.clone()
    }
}
#[doc = "Half-open UTF-8 byte range `[start, end)` within the analyzed text."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Half-open UTF-8 byte range `[start, end)` within the analyzed text.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"end\","]
#[doc = "    \"start\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"end\": {"]
#[doc = "      \"description\": \"Exclusive end, as a UTF-8 byte offset.\","]
#[doc = "      \"type\": \"integer\","]
#[doc = "      \"minimum\": 0.0"]
#[doc = "    },"]
#[doc = "    \"start\": {"]
#[doc = "      \"description\": \"Inclusive start, as a UTF-8 byte offset.\","]
#[doc = "      \"type\": \"integer\","]
#[doc = "      \"minimum\": 0.0"]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Span {
    #[doc = "Exclusive end, as a UTF-8 byte offset."]
    pub end: u64,
    #[doc = "Inclusive start, as a UTF-8 byte offset."]
    pub start: u64,
}
impl ::std::convert::From<&Span> for Span {
    fn from(value: &Span) -> Self {
        value.clone()
    }
}
#[doc = "Named scalar projection. Decimal values preserve original JSON spelling."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Named scalar projection. Decimal values preserve original JSON spelling.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"kind\","]
#[doc = "    \"value\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"kind\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"string\""]
#[doc = "    },"]
#[doc = "    \"value\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StringValue {
    pub kind: ::std::string::String,
    pub value: ::std::string::String,
}
impl ::std::convert::From<&StringValue> for StringValue {
    fn from(value: &StringValue) -> Self {
        value.clone()
    }
}
#[doc = "Complete named scalar selection from a single JSON or YAML root record."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Complete named scalar selection from a single JSON or YAML root record.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"complete\","]
#[doc = "    \"fields\","]
#[doc = "    \"identity\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/structured-fields@1\""]
#[doc = "    },"]
#[doc = "    \"complete\": {"]
#[doc = "      \"type\": \"boolean\","]
#[doc = "      \"const\": true"]
#[doc = "    },"]
#[doc = "    \"fields\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/ScalarField\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"identity\": {"]
#[doc = "      \"description\": \"Includes selectors and aliases, so different projections have different identities.\","]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"$ref\": \"#/$defs/SourceIdentity\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StructuredFields {
    pub capability: ::std::string::String,
    pub complete: bool,
    pub fields: ::std::vec::Vec<ScalarField>,
    #[doc = "Includes selectors and aliases, so different projections have different identities."]
    pub identity: ::std::string::String,
    pub snapshot: Snapshot,
    pub source: SourceIdentity,
}
impl ::std::convert::From<&StructuredFields> for StructuredFields {
    fn from(value: &StructuredFields) -> Self {
        value.clone()
    }
}
#[doc = "Bounded enumeration, retaining malformed records and original field evidence."]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"description\": \"Bounded enumeration, retaining malformed records and original field evidence.\","]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"capability\","]
#[doc = "    \"complete\","]
#[doc = "    \"errors\","]
#[doc = "    \"fields\","]
#[doc = "    \"identity\","]
#[doc = "    \"records\","]
#[doc = "    \"selector\","]
#[doc = "    \"snapshot\","]
#[doc = "    \"source\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"capability\": {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"omnicaliber/structured-records@1\""]
#[doc = "    },"]
#[doc = "    \"complete\": {"]
#[doc = "      \"type\": \"boolean\","]
#[doc = "      \"const\": true"]
#[doc = "    },"]
#[doc = "    \"errors\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"type\": \"string\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"fields\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/ScalarField\""]
#[doc = "      }"]
#[doc = "    },"]
#[doc = "    \"identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"records\": {"]
#[doc = "      \"type\": \"array\","]
#[doc = "      \"items\": {"]
#[doc = "        \"$ref\": \"#/$defs/ProjectedRecord\""]
#[doc = "      },"]
#[doc = "      \"maxItems\": 256"]
#[doc = "    },"]
#[doc = "    \"selector\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"snapshot\": {"]
#[doc = "      \"$ref\": \"#/$defs/Snapshot\""]
#[doc = "    },"]
#[doc = "    \"source\": {"]
#[doc = "      \"$ref\": \"#/$defs/SourceIdentity\""]
#[doc = "    }"]
#[doc = "  },"]
#[doc = "  \"additionalProperties\": false"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StructuredRecords {
    pub capability: ::std::string::String,
    pub complete: bool,
    pub errors: ::std::vec::Vec<::std::string::String>,
    pub fields: ::std::vec::Vec<ScalarField>,
    pub identity: ::std::string::String,
    pub records: ::std::vec::Vec<ProjectedRecord>,
    pub selector: ::std::string::String,
    pub snapshot: Snapshot,
    pub source: SourceIdentity,
}
impl ::std::convert::From<&StructuredRecords> for StructuredRecords {
    fn from(value: &StructuredRecords) -> Self {
        value.clone()
    }
}
#[doc = "`TargetOutcome`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"type\": \"object\","]
#[doc = "  \"required\": ["]
#[doc = "    \"identity\","]
#[doc = "    \"input\","]
#[doc = "    \"reason\","]
#[doc = "    \"status\","]
#[doc = "    \"target\""]
#[doc = "  ],"]
#[doc = "  \"properties\": {"]
#[doc = "    \"identity\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"input\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"reason\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    },"]
#[doc = "    \"status\": {"]
#[doc = "      \"anyOf\": ["]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"failed\""]
#[doc = "        },"]
#[doc = "        {"]
#[doc = "          \"type\": \"string\","]
#[doc = "          \"const\": \"inconclusive\""]
#[doc = "        }"]
#[doc = "      ]"]
#[doc = "    },"]
#[doc = "    \"target\": {"]
#[doc = "      \"type\": \"string\""]
#[doc = "    }"]
#[doc = "  }"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TargetOutcome {
    pub identity: ::std::string::String,
    pub input: ::std::string::String,
    pub reason: ::std::string::String,
    pub status: TargetOutcomeStatus,
    pub target: ::std::string::String,
}
impl ::std::convert::From<&TargetOutcome> for TargetOutcome {
    fn from(value: &TargetOutcome) -> Self {
        value.clone()
    }
}
#[doc = "`TargetOutcomeStatus`"]
#[doc = r""]
#[doc = r" <details><summary>JSON schema</summary>"]
#[doc = r""]
#[doc = r" ```json"]
#[doc = "{"]
#[doc = "  \"anyOf\": ["]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"failed\""]
#[doc = "    },"]
#[doc = "    {"]
#[doc = "      \"type\": \"string\","]
#[doc = "      \"const\": \"inconclusive\""]
#[doc = "    }"]
#[doc = "  ]"]
#[doc = "}"]
#[doc = r" ```"]
#[doc = r" </details>"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum TargetOutcomeStatus {
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "inconclusive")]
    Inconclusive,
}
impl ::std::convert::From<&Self> for TargetOutcomeStatus {
    fn from(value: &TargetOutcomeStatus) -> Self {
        value.clone()
    }
}
impl ::std::fmt::Display for TargetOutcomeStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Failed => f.write_str("failed"),
            Self::Inconclusive => f.write_str("inconclusive"),
        }
    }
}
impl ::std::str::FromStr for TargetOutcomeStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "failed" => Ok(Self::Failed),
            "inconclusive" => Ok(Self::Inconclusive),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for TargetOutcomeStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<&::std::string::String> for TargetOutcomeStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: &::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for TargetOutcomeStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
