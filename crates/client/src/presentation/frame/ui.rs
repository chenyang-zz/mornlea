use super::*;

impl InventoryUiRecord {
    pub fn try_new(
        header: RecordHeader,
        view: InventoryUiView,
        token: Option<ContainerToken>,
        outcome: Option<UiOutcome>,
    ) -> Result<Self, ClientError> {
        Ok(Self {
            header,
            view,
            token,
            crafting_token: None,
            outcome,
        })
    }

    pub fn with_crafting_token(mut self, token: CraftingViewToken) -> Self {
        self.crafting_token = Some(token);
        self
    }

    pub fn header(&self) -> &RecordHeader {
        &self.header
    }

    pub fn view(&self) -> &InventoryUiView {
        &self.view
    }

    pub fn token(&self) -> Option<&ContainerToken> {
        self.token.as_ref()
    }

    pub fn crafting_token(&self) -> Option<&CraftingViewToken> {
        self.crafting_token.as_ref()
    }

    pub fn outcome(&self) -> Option<&UiOutcome> {
        self.outcome.as_ref()
    }
}

impl WorldUiRecord {
    pub fn try_new(header: RecordHeader, view: WorldUiView) -> Result<Self, ClientError> {
        Ok(Self { header, view })
    }

    pub fn header(&self) -> &RecordHeader {
        &self.header
    }

    pub fn view(&self) -> &WorldUiView {
        &self.view
    }
}
