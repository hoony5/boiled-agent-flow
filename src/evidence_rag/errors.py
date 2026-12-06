"""The reusable engine does not depend on Agent Flow's error types."""


class EvidenceRagError(ValueError):
    """Invalid source, context contract, or index state."""
