//! `ImportService`: location history from before Tokuly ([`crate::imports`]).
use connectrpc::{RequestContext, ServiceRequest, ServiceResult};
use tokuly_core::prelude::*;
use tokuly_proto::geo::*;

use crate::Geo;

#[protovalidate_buffa::connect_impl]
impl ImportService for Geo {
    async fn start_import(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, StartImportRequest>,
    ) -> ServiceResult<StartImportResponse> {
        handle(async {
            let user_id = ctx.user_id()?;
            let import = self.start_import(user_id, request.asset_id, request.shared).await?;
            ok(StartImportResponse { import: import.into(), ..Default::default() })
        })
        .await
    }

    async fn get_import(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, GetImportRequest>,
    ) -> ServiceResult<GetImportResponse> {
        handle(async {
            let user_id = ctx.user_id()?;
            let import = self.get_import(user_id, request.import_id).await?;
            ok(GetImportResponse { import: import.into(), ..Default::default() })
        })
        .await
    }

    async fn list_imports(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, ListImportsRequest>,
    ) -> ServiceResult<ListImportsResponse> {
        handle(async {
            let user_id = ctx.user_id()?;
            let (imports, page) = self.list_imports(user_id, Page::from_view(request.page.as_option(), 50)).await?;
            ok(ListImportsResponse { imports, page: page.into(), ..Default::default() })
        })
        .await
    }

    async fn set_import_shared(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, SetImportSharedRequest>,
    ) -> ServiceResult<SetImportSharedResponse> {
        handle(async {
            let user_id = ctx.user_id()?;
            let import = self.set_import_shared(user_id, request.import_id, request.shared).await?;
            ok(SetImportSharedResponse { import: import.into(), ..Default::default() })
        })
        .await
    }

    async fn cancel_import(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, CancelImportRequest>,
    ) -> ServiceResult<CancelImportResponse> {
        handle(async {
            let user_id = ctx.user_id()?;
            let import = self.cancel_import(user_id, request.import_id).await?;
            ok(CancelImportResponse { import: import.into(), ..Default::default() })
        })
        .await
    }

    async fn undo_import(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, UndoImportRequest>,
    ) -> ServiceResult<UndoImportResponse> {
        handle(async {
            let user_id = ctx.user_id()?;
            let import = self.undo_import(user_id, request.import_id).await?;
            ok(UndoImportResponse { import: import.into(), ..Default::default() })
        })
        .await
    }
}
