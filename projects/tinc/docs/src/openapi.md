# OpenAPI

`TincService::openapi_schema` returns the OpenAPI 3.1 document of a service, with paths,
parameters, bodies and the JSON schema of every message. Constraints that have a JSON schema
form, such as `max_len` or `gte`, appear in it. Merge the documents of several services to
publish one API description.
