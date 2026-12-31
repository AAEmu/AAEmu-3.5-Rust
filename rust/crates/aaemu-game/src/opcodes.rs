//! Opcode tables for the 3.5 client (ArcheAge Classic 3.5, `aac35@16055`,
//! `skills/x2game`).
//!
//! Base values come from `AAC3500` (`Core/Packets/{C2G/CSOffsets,G2C/SCOffsets,`
//! `Proxy/PPOffsets,G2L/GLOffsets,L2G/LGOffsets}.cs`); values marked in `overrides` and
//! client class names were verified against `skills/x2game/analysis/x2game.i64` with
//! IDA Pro (`Docs/x2game-verification.md`). `0xfff` marks packets the 3.5 offsets
//! leave unassigned.
#![allow(non_upper_case_globals, dead_code)]

/// `CSOffsets`
pub mod cs {
    pub const X2EnterWorldPacket: u16 = 0x000;
    pub const CSResturnAddrsPacket: u16 = 0x010;
    pub const CSResturnAddrs_05_Packet: u16 = 0x010;
    pub const CSHgResponsePacket: u16 = 0x090;
    pub const CSHgResponse_05_Packet: u16 = 0x0af;
    pub const CSAesXorKeyPacket: u16 = 0x094;
    pub const CSAesXorKey_05_Packet: u16 = 0x094;
    pub const CSGameGuardPacket: u16 = 0xfff;
    pub const CSRequestTodayAssignmentPacket: u16 = 0x061;
    pub const CSRequestSkipClientDrivenIndunPacket: u16 = 0x19f;
    pub const CSRemoveClientNpcPacket: u16 = 0x0c4;
    pub const CSMoveUnitPacket: u16 = 0x0fe;
    pub const CSCofferInteractionPacket: u16 = 0x0c1;
    pub const CSRequestCommonFarmListPacket: u16 = 0x14b;
    pub const CSChallengeDuelPacket: u16 = 0x02b;
    pub const CSStartDuelPacket: u16 = 0x00e;
    pub const off_39CFB1AC: u16 = 0x0a6;
    pub const CSActivateHeirSkillPacket: u16 = 0x08a;
    pub const CSResetHeirSkillPacket: u16 = 0x0f3;
    pub const CSHeroRankingListPacket: u16 = 0x0f1;
    pub const CSHeroCandidateListPacket: u16 = 0x084;
    pub const CSHeroAbstainPacket: u16 = 0x0b2;
    pub const CSHeroVotingPacket: u16 = 0x1bc;
    pub const CSConvertItemLookPacket: u16 = 0x0db;
    pub const CSConvertItemLook2Packet: u16 = 0x124;
    pub const CSSetPingPosPacket: u16 = 0x005;
    pub const CSUpdateExploredRegionPacket: u16 = 0x07d;
    pub const CSICSMoneyRequestPacket: u16 = 0x0ab;
    pub const CSPremiumServiceBuyPacket: u16 = 0x171;
    pub const CSSetVisiblePremiumServicePacket: u16 = 0x022;
    pub const CSAddReputationPacket: u16 = 0x121;
    pub const off_39CFC260: u16 = 0x14e;
    pub const CSGetResidentDescPacket: u16 = 0x068;
    pub const CSRefreshResidentMembersPacket: u16 = 0x126;
    pub const CSGetResidentZoneListPacket: u16 = 0x1a8;
    pub const CSResidentFireNuonsArrowPacket: u16 = 0x0cd;
    pub const CSUseBlessUthstinInitStatsPacket: u16 = 0x07f;
    pub const CSUseBlessUthstinExtendMaxStatsPacket: u16 = 0x17d;
    pub const CSBlessUthstinUseApplyStatsItemPacket: u16 = 0x1a0;
    pub const CSBlessUthstinApplyStatsPacket: u16 = 0x0e1;
    pub const CSEventCenterAddAttendancePacket: u16 = 0x019;
    pub const CSRequestGameEventInfoPacket: u16 = 0x151;
    pub const off_39CFDBB8: u16 = 0x014;
    pub const off_39CFDBC4: u16 = 0x17f;
    pub const CSChangeMateNamePacket: u16 = 0x05d;
    pub const CSSendNationMemberCountListPacket: u16 = 0x055;
    pub const CSNationSendExpeditionImmigrationAcceptRejectPacket: u16 = 0x02d;
    pub const CSSendExpeditionImmigrationListPacket: u16 = 0x16b;
    pub const CSSendRelationFriendPacket: u16 = 0x079;
    pub const CSSendRelationVotePacket: u16 = 0x13b;
    pub const CSSendNationInfoSetPacket: u16 = 0x1b6;
    pub const CSSendNationInfoGetPacket: u16 = 0x0be;
    pub const CSRankCharacterPacket: u16 = 0x13c;
    pub const CSRankSnapshotPacket: u16 = 0x18c;
    pub const CSHeroRequestRankDataPacket: u16 = 0x0ef;
    pub const CSGetRankerInformationPacket: u16 = 0x081;
    pub const CSRequestRankerAppearancePacket: u16 = 0x138;
    pub const CSRequesthousingtradelistPacket: u16 = 0x19a;
    pub const CSRequestSecondPassKeyTablesPacket: u16 = 0x118;
    pub const CSCreateSecondPassPacket: u16 = 0x120;
    pub const CSChangeSecondPassPacket: u16 = 0x028;
    pub const CSClearSecondPassPacket: u16 = 0x0b1;
    pub const CSCheckSecondPassPacket: u16 = 0x098;
    pub const CSReplyImprisonOrTrialPacket: u16 = 0x161;
    pub const CSSkipFinalStatementPacket: u16 = 0x197;
    pub const CSReplyInviteJuryPacket: u16 = 0x05f;
    pub const CSJurySummonedPacket: u16 = 0x139;
    pub const CSJuryEndTestimonyPacket: u16 = 0x132;
    pub const CSCancelTrialPacket: u16 = 0x13d;
    pub const CSJurySentencePacket: u16 = 0x0d3;
    pub const CSReportCrimePacket: u16 = 0x035;
    pub const CSRequestJuryWaitingNumberPacket: u16 = 0x083;
    pub const CSRequestSetBountyPacket: u16 = 0x0ee;
    pub const CSUpdateBountyPacket: u16 = 0x18d;
    pub const CSTrialReportBadUserPacket: u16 = 0x099;
    pub const CSTrialRequestBadUserListPacket: u16 = 0x155;
    pub const off_39D02CF0: u16 = 0x11d;
    pub const CSSendUserMusicPacket: u16 = 0x041;
    pub const CSSaveUserMusicNotesPacket: u16 = 0x113;
    pub const CSRequestMusicNotesPacket: u16 = 0x053;
    pub const CSPauseUserMusicPacket: u16 = 0x107;
    pub const CSAppliedToInstantGamePacket: u16 = 0x067;
    pub const CSBagHandleSelectiveItemsPacket: u16 = 0x1b4;
    pub const CSSkillControllerStatePacket: u16 = 0x04d;
    pub const CSMountMatePacket: u16 = 0x0bc;
    pub const CSLeaveWorldPacket: u16 = 0x093;
    pub const CSCancelLeaveWorldPacket: u16 = 0x114;
    pub const CSIdleStatusPacket: u16 = 0x0bf;
    pub const CSChangeClientNpcTargetPacket: u16 = 0x0c3;
    pub const CSCompletedCinemaPacket: u16 = 0x043;
    pub const CSCheckDemoModePacket: u16 = 0x1a5;
    pub const CSDemoCharResetPacket: u16 = 0x173;
    pub const CSConsoleCmdUsedPacket: u16 = 0x03c;
    pub const CSEditorGameModePacket: u16 = 0x04e;
    pub const CSInteractGimmickPacket: u16 = 0x133;
    pub const CSWorldRaycastingPacket: u16 = 0x025;
    pub const CSScEnterWorldResponsePacket: u16 = 0x158;
    pub const CSOpenExpeditionImmigrationRequestPacket: u16 = 0x180;
    pub const CSNationGetNationNamePacket: u16 = 0x0e2;
    pub const CSRefreshInCharacterListPacket: u16 = 0x18f;
    pub const CSDeleteCharacterPacket: u16 = 0x09a;
    pub const CSCancelCharacterDeletePacket: u16 = 0x080;
    pub const CSSelectCharacterPacket: u16 = 0x03d;
    pub const CSCharacterConnectionRestrictPacket: u16 = 0x170;
    pub const CSNotifyInGamePacket: u16 = 0x108;
    pub const CSNotifyInGameCompletedPacket: u16 = 0x045;
    pub const CSChangeTargetPacket: u16 = 0x16e;
    pub const off_39D1424C: u16 = 0x009;
    pub const CSGetSiegeAuctionBidCurrencyPacket: u16 = 0x1a9;
    pub const CSResurrectCharacterPacket: u16 = 0x0f0;
    pub const off_39D14270: u16 = 0x1a6;
    pub const CSCriminalLockedPacket: u16 = 0x0d5;
    pub const CSExpressEmotionPacket: u16 = 0x140;
    pub const CSUnhangPacket: u16 = 0x076;
    pub const CSChangeAppellationPacket: u16 = 0x1b5;
    pub const CSStartedCinemaPacket: u16 = 0x111;
    pub const CSBroadcastVisualOptionPacket: u16 = 0x0d0;
    pub const CSBroadcastOpenEquipInfoPacket: u16 = 0x0f8;
    pub const CSRestrictCheckPacket: u16 = 0x01c;
    pub const CSICSMenuListRequestPacket: u16 = 0x106;
    pub const CSICSGoodsListRequestPacket: u16 = 0x0ce;
    pub const CSICSBuyGoodRequestPacket: u16 = 0x0ec;
    pub const CSPremiumServiceMsgPacket: u16 = 0x048;
    pub const CSProtectSensitiveOperationPacket: u16 = 0x1ac;
    pub const CSCancelSensitiveOperationVerifyPacket: u16 = 0x127;
    pub const CSAntibotDataPacket: u16 = 0xfff;
    pub const CSBuyAaPointPacket: u16 = 0x044;
    pub const CSRequestTencentFatigueInfoPacket: u16 = 0x15e;
    pub const CSPremiumServiceListPacket: u16 = 0x199;
    pub const CSRequestSysInstanceIndexPacket: u16 = 0x03e;
    pub const CSQuitResponsePacket: u16 = 0x0fc;
    pub const CSSecurityReportPacket: u16 = 0x0fb;
    pub const CSEnprotectStubCallResponsePacket: u16 = 0x0f9;
    pub const CSRepresentCharacterPacket: u16 = 0x15b;
    pub const off_39D1439C: u16 = 0x19d;
    pub const CSStoppedCinema: u16 = 0x196;
    pub const CSCreateCharacterPacket: u16 = 0x0b8;
    pub const CSEditCharacterPacket: u16 = 0x156;
    pub const CSSpawnCharacterPacket: u16 = 0x12c;
    pub const CSSpawnCharacter2Packet: u16 = 0x089;
    pub const CSNotifySubZonePacket: u16 = 0x0f6;
    pub const CSSaveTutorialPacket: u16 = 0x051;
    pub const CSRequestUIDataPacket: u16 = 0x1bb;
    pub const CSSaveUIDataPacket: u16 = 0x054;
    pub const CSBeautyShopDataPacket: u16 = 0x0ae;
    pub const CSDominionUpdateTaxRatePacket: u16 = 0x08e;
    pub const CSDominionUpdateNationalTaxRatePacket: u16 = 0x157;
    pub const CSRequestCharacterBriefPacket: u16 = 0x11a;
    pub const CSExpeditionCreatePacket: u16 = 0x0b5;
    pub const CSExpeditionChangeRolePolicyPacket: u16 = 0x1aa;
    pub const CSExpeditionChangeMemberRolePacket: u16 = 0x141;
    pub const CSExpeditionChangeOwnerPacket: u16 = 0x147;
    pub const CSChangeNationOwnerPacket: u16 = 0x0a3;
    pub const CSExpeditionRenamePacket: u16 = 0x0ca;
    pub const CSExpeditionDismissPacket: u16 = 0x00c;
    pub const CSExpeditionInvitePacket: u16 = 0x0ac;
    pub const CSExpeditionLeavePacket: u16 = 0x11e;
    pub const CSExpeditionKickPacket: u16 = 0x023;
    pub const CSExpeditionBeginnerJoinPacket: u16 = 0x0e9;
    pub const CSDeclareExpeditionWarPacket: u16 = 0x1a3;
    pub const CSFactionGetDeclarationMoneyPacket: u16 = 0x0fd;
    pub const CSRequestExpeditionWarKillScorePacket: u16 = 0x00d;
    pub const CSFactionGetExpeditionWarHistoryPacket: u16 = 0x1b7;
    pub const CSFactionCancelProtectionPacket: u16 = 0x185;
    pub const CSFactionImmigrationInvitePacket: u16 = 0x09d;
    pub const CSFactionImmigrationInviteReplyPacket: u16 = 0x164;
    pub const CSFactionImmigrateToOriginPacket: u16 = 0x07a;
    pub const CSFactionKickToOriginPacket: u16 = 0x11f;
    pub const CSFactionMobilizationOrderPacket: u16 = 0x19b;
    pub const CSFactionCheckExpeditionExpNextDayPacket: u16 = 0x0aa;
    pub const CSFactionSetExpeditionLevelUpPacket: u16 = 0x07e;
    pub const CSFactionSetExpeditionMotdPacket: u16 = 0x0cc;
    pub const CSFactionSetMyExpeditionInterestPacket: u16 = 0x1a1;
    pub const off_39D31BFC: u16 = 0x186;
    pub const CSExpeditionReplyInvitationPacket: u16 = 0x02a;
    pub const CSFamilyInviteMemberPacket: u16 = 0x0b7;
    pub const CSFamilyLeavePacket: u16 = 0x011;
    pub const CSFamilyKickPacket: u16 = 0x137;
    pub const CSFamilyChangeTitlePacket: u16 = 0x134;
    pub const CSFamilyChangeOwnerPacket: u16 = 0x004;
    pub const CSFamilySetNamePacket: u16 = 0x01e;
    pub const CSFamilySetContentPacket: u16 = 0x115;
    pub const CSFamilyOpenIncreaseMemberPacket: u16 = 0x036;
    pub const CSFamilyChangeMemberRolePacket: u16 = 0x0cf;
    pub const CSFamilyReplyInvitationPacket: u16 = 0x193;
    pub const CSAddFriendPacket: u16 = 0x06d;
    pub const CSDeleteFriendPacket: u16 = 0x0d8;
    pub const CSAddBlockedUserPacket: u16 = 0x031;
    pub const CSDeleteBlockedUserPacket: u16 = 0x12b;
    pub const CSInviteAreaToTeamPacket: u16 = 0x109;
    pub const CSInviteToTeamPacket: u16 = 0x073;
    pub const CSReplyToJoinTeamPacket: u16 = 0x075;
    pub const CSLeaveTeamPacket: u16 = 0x15d;
    pub const CSKickTeamMemberPacket: u16 = 0x0f5;
    pub const CSMakeTeamOwnerPacket: u16 = 0x12e;
    pub const CSConvertToRaidTeamPacket: u16 = 0x001;
    pub const CSMoveTeamMemberPacket: u16 = 0x194;
    pub const CSDismissTeamPacket: u16 = 0x0ed;
    pub const CSSetTeamMemberRolePacket: u16 = 0x027;
    pub const CSSetOverHeadMarkerPacket: u16 = 0x091;
    pub const CSAskRiskyTeamActionPacket: u16 = 0x153;
    pub const CSTeamAcceptHandOverOwnerPacket: u16 = 0x02c;
    pub const CSTeamAcceptOwnerOfferPacket: u16 = 0x072;
    pub const CSTransferTelescopeUnitsPacket: u16 = 0x1ad;
    pub const CSChangeLootingRulePacket: u16 = 0x110;
    pub const CSRenameCharacterPacket: u16 = 0x037;
    pub const CSUpdateActionSlotPacket: u16 = 0x17e;
    pub const CSUsePortalPacket: u16 = 0x168;
    pub const CSUpgradeExpertLimitPacket: u16 = 0x177;
    pub const CSDowngradeExpertLimitPacket: u16 = 0x129;
    pub const CSExpandExpertPacket: u16 = 0x097;
    pub const CSEnterSysInstancePacket: u16 = 0x013;
    pub const CSEndPortalInteractionPacket: u16 = 0x047;
    pub const CSCreateShipyardPacket: u16 = 0x04b;
    pub const CSCreateHousePacket: u16 = 0x04f;
    pub const CSLeaveBeautyShopPacket: u16 = 0x166;
    pub const CSConstructHouseTaxPacket: u16 = 0x069;
    pub const CSChangeHouseNamePacket: u16 = 0x0e7;
    pub const CSChangeHousePermissionPacket: u16 = 0x0c8;
    pub const CSRequestHouseTaxPacket: u16 = 0x0de;
    pub const CSPerpayHouseTaxPacket: u16 = 0x117;
    pub const CSAllowRecoverPacket: u16 = 0x16f;
    pub const CSSellHouseCancelPacket: u16 = 0x08f;
    pub const CSDecorateHousePacket: u16 = 0x0b0;
    pub const CSSellHousePacket: u16 = 0x178;
    pub const CSBuyHousePacket: u16 = 0x016;
    pub const CSRotateHousePacket: u16 = 0x05a;
    pub const CSRemoveMatePacket: u16 = 0x078;
    pub const CSChangeMateTargetPacket: u16 = 0x15c;
    pub const CSChangeMateUserStatePacket: u16 = 0x16d;
    pub const CSSpawnSlavePacket: u16 = 0x017;
    pub const CSDespawnSlavePacket: u16 = 0x0bd;
    pub const CSDestroySlavePacket: u16 = 0x152;
    pub const CSBindSlavePacket: u16 = 0x1ba;
    pub const CSBoardingTransferPacket: u16 = 0x18e;
    pub const CSRemoveAllFieldSlavesPacket: u16 = 0xfff;
    pub const CSTurretStatePacket: u16 = 0x12d;
    pub const CSCreateSkillControllerPacket: u16 = 0x05e;
    pub const CSJoinTrialAudiencePacket: u16 = 0x09b;
    pub const CSLeaveTrialAudiencePacket: u16 = 0x0fa;
    pub const CSUnMountMatePacket: u16 = 0x181;
    pub const CSDetachFromDoodadPacket: u16 = 0x064;
    pub const CSInstanceLoadedPacket: u16 = 0x195;
    pub const CSApplyToInstantGamePacket: u16 = 0x0e5;
    pub const CSCancelInstantGamePacket: u16 = 0x13e;
    pub const CSJoinInstantGamePacket: u16 = 0x0c0;
    pub const CSEnteredInstantGameWorldPacket: u16 = 0x0c5;
    pub const CSLeaveInstantGamePacket: u16 = 0x029;
    pub const CSPickBuffInstantGamePacket: u16 = 0x056;
    pub const CSBattlefieldPickshipPacket: u16 = 0x0a5;
    pub const off_39D36DE0: u16 = 0x1a2;
    pub const CSRequestPermissionToPlayCinemaForDirectingModePacket: u16 = 0x1a7;
    pub const CSStartQuestContextPacket: u16 = 0x105;
    pub const CSCompleteQuestContextPacket: u16 = 0x18a;
    pub const CSDropQuestContextPacket: u16 = 0x03a;
    pub const CSQuestTalkMadePacket: u16 = 0x074;
    pub const CSQuestStartWithParamPacket: u16 = 0x060;
    pub const CSTryQuestCompleteAsLetItDonePacket: u16 = 0x026;
    pub const CSRestartMainQuestPacket: u16 = 0x0a8;
    pub const CSLearnSkillPacket: u16 = 0x087;
    pub const CSLearnBuffPacket: u16 = 0x086;
    pub const CSResetSkillsPacket: u16 = 0x1b3;
    pub const CSSwapAbilityPacket: u16 = 0x10a;
    pub const CSSelectHighAbilityPacket: u16 = 0x11b;
    pub const CSHeirLevelUpPacket: u16 = 0x123;
    pub const off_39D37D88: u16 = 0x0b4;
    pub const CSRemoveBuffPacket: u16 = 0x0da;
    pub const CSStopCastingPacket: u16 = 0x112;
    pub const CSDeletePortalPacket: u16 = 0x07b;
    pub const CSIndunDirectTelPacket: u16 = 0x10f;
    pub const CSSetForceAttackPacket: u16 = 0x1b9;
    pub const CSStartSkillPacket: u16 = 0x1a4;
    pub const CSFireCastingSkillPacket: u16 = 0x119;
    pub const CSStopLootingPacket: u16 = 0x0a9;
    pub const CSCreateDoodadPacket: u16 = 0x10b;
    pub const CSNaviTeleportPacket: u16 = 0x03f;
    pub const CSNaviOpenPortalPacket: u16 = 0x17a;
    pub const CSNaviOpenBountyPacket: u16 = 0x085;
    pub const CSSetLogicDoodadPacket: u16 = 0x0c2;
    pub const CSCleanupLogicLinkPacket: u16 = 0x162;
    pub const CSSelectInteractionExPacket: u16 = 0x130;
    pub const CSChangeDoodadDataPacket: u16 = 0x0d9;
    pub const CSBuyItemsPacket: u16 = 0x082;
    pub const off_39D39A80: u16 = 0x1b1;
    pub const off_39D39A8C: u16 = 0x190;
    pub const CSItemChangerPacket: u16 = 0x00f;
    pub const CSUnitAttachedPacket: u16 = 0x131;
    pub const CSInteractNPCPacket: u16 = 0x0a7;
    pub const CSInteractNPCEndPacket: u16 = 0x0e0;
    pub const CSStartInteractionPacket: u16 = 0x11c;
    pub const CSBeautyShopBypassPacket: u16 = 0x187;
    pub const CSSpecialtyRatioPacket: u16 = 0x145;
    pub const CSJoinUserChatChannelPacket: u16 = 0x049;
    pub const CSLeaveChatChannelPacket: u16 = 0x1ae;
    pub const CSSendChatMessagePacket: u16 = 0x191;
    pub const CSRollDicePacket: u16 = 0x0d2;
    pub const CSSendMailPacket: u16 = 0x09f;
    pub const CSListMailPacket: u16 = 0x092;
    pub const CSListMailContinuePacket: u16 = 0x095;
    pub const CSReadMailPacket: u16 = 0x08c;
    pub const CSTakeAttachmentMoneyPacket: u16 = 0x16c;
    pub const CSTakeAttachmentSequentiallyPacket: u16 = 0x01b;
    pub const CSPayChargeMoneyPacket: u16 = 0x06c;
    pub const CSDeleteMailPacket: u16 = 0x143;
    pub const CSReportSpamPacket: u16 = 0x154;
    pub const CSReturnMailPacket: u16 = 0x071;
    pub const CSTakeAllAttachmentItemPacket: u16 = 0x066;
    pub const CSTakeAttachmentItemPacket: u16 = 0x176;
    pub const CSActiveWeaponChangedPacket: u16 = 0x0a4;
    pub const off_39D3CD18: u16 = 0x0c7;
    pub const off_39D3CD50: u16 = 0x0c9;
    pub const CSRequestExpandAbilitySetSlotPacket: u16 = 0x006;
    pub const CSSaveAbilitySetPacket: u16 = 0x0d7;
    pub const CSDeleteAbilitySetPacket: u16 = 0x057;
    pub const CSRepairSlaveItemsPacket: u16 = 0x06a;
    pub const CSRepairPetItemsPacket: u16 = 0x040;
    pub const CSFactionIssuanceOfMobilizationOrderPacket: u16 = 0x148;
    pub const CSGetExpeditionMyRecruitmentsPacket: u16 = 0x08b;
    pub const CSExpeditionRecruitmentAddPacket: u16 = 0x0a1;
    pub const CSExpeditionRecruitmentDeletePacket: u16 = 0x09c;
    pub const CSGetExpeditionApplicantsPacket: u16 = 0x01a;
    pub const CSExpeditionApplicantAddPacket: u16 = 0x0f2;
    pub const CSExpeditionApplicantDeletePacket: u16 = 0x179;
    pub const CSExpeditionApplicantAcceptPacket: u16 = 0x030;
    pub const CSExpeditionApplicantRejectPacket: u16 = 0x059;
    pub const CSExpeditionSummonPacket: u16 = 0x189;
    pub const CSExpeditionSummonReplyPacket: u16 = 0x10e;
    pub const CSInstantTimePacket: u16 = 0x183;
    pub const CSSetHouseAllowRecoverPacket: u16 = 0x16f;
    pub const CSRefreshBotCheckInfoPacket: u16 = 0x167;
    pub const CSAnswerBotCheckPacket: u16 = 0x0a2;
    pub const CSChangeSlaveNamePacket: u16 = 0x012;
    pub const CSUseTeleportPacket: u16 = 0x149;
    pub const CSAuctionPostPacket: u16 = 0x136;
    pub const CSAuctionSearchPacket: u16 = 0x033;
    pub const CSAuctionMyBidListPacket: u16 = 0x0ea;
    pub const CSAuctionLowestPricePacket: u16 = 0x15a;
    pub const CSAuctionSearchSoldRecordPacket: u16 = 0x0e8;
    pub const CSAuctionCancelPacket: u16 = 0x10c;
    pub const CSAuctionBidPacket: u16 = 0x06e;
    pub const CSExecuteCraftPacket: u16 = 0x088;
    pub const CSSetLpManageCharacterPacket: u16 = 0x077;
    pub const CSSetCraftingPayPacket: u16 = 0x034;
    pub const CSDestroyItemPacket: u16 = 0x150;
    pub const CSSplitBagItemPacket: u16 = 0x10d;
    pub const CSSwapItemsPacket: u16 = 0x06b;
    pub const CSSplitCofferItemPacket: u16 = 0x0dc;
    pub const CSSwapCofferItemsPacket: u16 = 0x058;
    pub const CSExpandSlotsPacket: u16 = 0x184;
    pub const CSDepositMoneyPacket: u16 = 0x17b;
    pub const CSWithdrawMoneyPacket: u16 = 0x1af;
    pub const CSItemSecurePacket: u16 = 0x198;
    pub const CSItemUnsecurePacket: u16 = 0x142;
    pub const CSEquipmentsSecurePacket: u16 = 0x163;
    pub const CSEquipmentsUnsecurePacket: u16 = 0x17c;
    pub const CSRepairSingleEquipmentPacket: u16 = 0x146;
    pub const CSRepairAllEquipmentsPacket: u16 = 0x175;
    pub const CSChangeAutoUseAaPointPacket: u16 = 0x021;
    pub const CSThisTimeUnpackPacket: u16 = 0x0e4;
    pub const CSTakeScheduleItemPacket: u16 = 0x09e;
    pub const CSChangeMateEquipmentPacket: u16 = 0x188;
    pub const CSChangeSlaveEquipmentPacket: u16 = 0x05c;
    pub const CSLoginUccItemsPacket: u16 = 0x003;
    pub const CSLootOpenBagPacket: u16 = 0x0ba;
    pub const CSLootItemPacket: u16 = 0x015;
    pub const CSLootCloseBagPacket: u16 = 0x063;
    pub const CSLootDicePacket: u16 = 0x0dd;
    pub const CSSellBackpackGoodsPacket: u16 = 0x070;
    pub const off_39D51914: u16 = 0x19c;
    pub const off_39D51920: u16 = 0x172;
    pub const CSSellItemsPacket: u16 = 0x104;
    pub const CSListSoldItemPacket: u16 = 0x0e3;
    pub const CSRequestSpecialtyCurrentPacket: u16 = 0x122;
    pub const CSStartTradePacket: u16 = 0x0d1;
    pub const CSCanStartTradePacket: u16 = 0x1b8;
    pub const CSCannotStartTradePacket: u16 = 0x096;
    pub const CSCancelTradePacket: u16 = 0x00a;
    pub const CSPutupTradeItemPacket: u16 = 0x0df;
    pub const CSTakedownItemPacket: u16 = 0x0cb;
    pub const CSTradeLockPacket: u16 = 0x02f;
    pub const CSTradeOkPacket: u16 = 0x14d;
    pub const CSPutupTradeMoneyPacket: u16 = 0x159;
    pub const CSReportSpammerPacket: u16 = 0x046;
    pub const CSAcceptCheatQuestContextPacket: u16 = 0xfff;
    pub const CSAllowHousingRecoverPacket: u16 = 0x01d;
    pub const CSBidAuctionPacket: u16 = 0x06e;
    pub const CSBuyCoinItemPacket: u16 = 0xfff;
    pub const CSBuyPriestBuffPacket: u16 = 0xfff;
    pub const CSBuySpecialtyItemPacket: u16 = 0xfff;
    pub const CSCancelAuctionPacket: u16 = 0x10c;
    pub const CSChangeDoodadPhasePacket: u16 = 0xfff;
    pub const CSChangeExpeditionMemberRolePacket: u16 = 0x141;
    pub const CSChangeExpeditionOwnerPacket: u16 = 0x147;
    pub const CSChangeExpeditionRolePolicyPacket: u16 = 0x1aa;
    pub const CSChangeExpeditionSponsorPacket: u16 = 0xfff;
    pub const CSChangeHousePayPacket: u16 = 0xfff;
    pub const CSChangeItemLookPacket: u16 = 0xfff;
    pub const CSChangeSlaveTargetPacket: u16 = 0xfff;
    pub const CSCharDetailPacket: u16 = 0xfff;
    pub const CSCreateExpeditionPacket: u16 = 0x0b5;
    pub const CSDiscardSlavePacket: u16 = 0x101;
    pub const CSDismissExpeditionPacket: u16 = 0x00c;
    pub const CSFactionDeclareHostilePacket: u16 = 0xfff;
    pub const CSInviteToExpeditionPacket: u16 = 0x0ac;
    pub const CSJuryVerdictPacket: u16 = 0x0d3;
    pub const CSKickFromExpeditionPacket: u16 = 0x023;
    pub const CSLeaveExpeditionPacket: u16 = 0x11e;
    pub const CSListCharacterPacket: u16 = 0xfff;
    pub const CSListSpecialtyGoodsPacket: u16 = 0x19c;
    pub const CSQuestStartWithPacket: u16 = 0xfff;
    pub const CSRenameExpeditionPacket: u16 = 0x0ca;
    pub const CSReplyExpeditionInvitationPacket: u16 = 0x02a;
    pub const CSRequestCharBriefPacket: u16 = 0x11a;
    pub const CSRequestSecondPasswordKeyTablesPacket: u16 = 0x118;
    pub const CSResetQuestContextPacket: u16 = 0xfff;
    pub const CSSaveDoodadUccStringPacket: u16 = 0xfff;
    pub const CSSearchListPacket: u16 = 0xfff;
    pub const CSSetTeamOfficerPacket: u16 = 0xfff;
    pub const CSSetupSecondPasswordPacket: u16 = 0xfff;
    pub const CSSpecialtyRecordLoadPacket: u16 = 0xfff;
    pub const CSTakedownTradeItemPacket: u16 = 0x0cb;
    pub const CSThisTimeUnpackItemPacket: u16 = 0x0e4;
    pub const CSUpdateDominionTaxRatePacket: u16 = 0x08e;
    pub const CSUpdateNationalTaxRatePacket: u16 = 0xfff;
    pub const CSRequestCommonFarmList: u16 = 0x14b;
    pub const CSRequestPermissionToPlayCinemaForDirectingMode: u16 = 0x1a7;
    pub const CSSetupSecondPassword: u16 = 0xfff;
    pub const CSTakeAttachmentSequentially: u16 = 0x01b;
    pub const CSUnbondDoodadPacket: u16 = 0x064;
    pub const CSUnknownInstancePacket: u16 = 0xfff;
    pub const CSExecuteCraft: u16 = 0x088;
    pub const CSICSMenuListPacket: u16 = 0x106;
    pub const CSICSGoodsListPacket: u16 = 0x0ce;
    pub const CSICSBuyGoodPacket: u16 = 0x0ec;
    pub const CSEndMusicPacket: u16 = 0xfff;
    pub const CSExitBeautySalonPacket: u16 = 0x166;
    pub const CSBeautyshopDataPacket: u16 = 0x0ae;
    pub const CSEnterBeautySalonPacket: u16 = 0xfff;
    pub const CSChangeAutoUseAAPointPacket: u16 = 0x021;
    pub const CSICSBuyAAPointPacket: u16 = 0x044;
    pub const CSRequestSetBountyMoneyPacket: u16 = 0x0ee;
    pub const CSSendBountyUpdatePacket: u16 = 0x18d;
    pub const CSSelectSysInstanceChannelPacket: u16 = 0xfff;
    pub const CSHangPacket: u16 = 0x131;
    pub const CSTeleportEndedPacket: u16 = 0x089;

    /// `(opcode, name)` pairs, for logging unknown / not-yet-ported packets.
    pub const NAMES: &[(u16, &str)] = &[
        (0x000, "X2EnterWorldPacket"),
        (0x001, "CSConvertToRaidTeamPacket"),
        (0x003, "CSLoginUccItemsPacket"),
        (0x004, "CSFamilyChangeOwnerPacket"),
        (0x005, "CSSetPingPosPacket"),
        (0x006, "CSRequestExpandAbilitySetSlotPacket"),
        (0x009, "off_39D1424C"),
        (0x00a, "CSCancelTradePacket"),
        (0x00c, "CSExpeditionDismissPacket"),
        (0x00d, "CSRequestExpeditionWarKillScorePacket"),
        (0x00e, "CSStartDuelPacket"),
        (0x00f, "CSItemChangerPacket"),
        (0x010, "CSResturnAddrsPacket"),
        (0x011, "CSFamilyLeavePacket"),
        (0x012, "CSChangeSlaveNamePacket"),
        (0x013, "CSEnterSysInstancePacket"),
        (0x014, "off_39CFDBB8"),
        (0x015, "CSLootItemPacket"),
        (0x016, "CSBuyHousePacket"),
        (0x017, "CSSpawnSlavePacket"),
        (0x019, "CSEventCenterAddAttendancePacket"),
        (0x01a, "CSGetExpeditionApplicantsPacket"),
        (0x01b, "CSTakeAttachmentSequentiallyPacket"),
        (0x01c, "CSRestrictCheckPacket"),
        (0x01d, "CSAllowHousingRecoverPacket"),
        (0x01e, "CSFamilySetNamePacket"),
        (0x021, "CSChangeAutoUseAaPointPacket"),
        (0x022, "CSSetVisiblePremiumServicePacket"),
        (0x023, "CSExpeditionKickPacket"),
        (0x025, "CSWorldRaycastingPacket"),
        (0x026, "CSTryQuestCompleteAsLetItDonePacket"),
        (0x027, "CSSetTeamMemberRolePacket"),
        (0x028, "CSChangeSecondPassPacket"),
        (0x029, "CSLeaveInstantGamePacket"),
        (0x02a, "CSExpeditionReplyInvitationPacket"),
        (0x02b, "CSChallengeDuelPacket"),
        (0x02c, "CSTeamAcceptHandOverOwnerPacket"),
        (0x02d, "CSNationSendExpeditionImmigrationAcceptRejectPacket"),
        (0x02f, "CSTradeLockPacket"),
        (0x030, "CSExpeditionApplicantAcceptPacket"),
        (0x031, "CSAddBlockedUserPacket"),
        (0x033, "CSAuctionSearchPacket"),
        (0x034, "CSSetCraftingPayPacket"),
        (0x035, "CSReportCrimePacket"),
        (0x036, "CSFamilyOpenIncreaseMemberPacket"),
        (0x037, "CSRenameCharacterPacket"),
        (0x03a, "CSDropQuestContextPacket"),
        (0x03c, "CSConsoleCmdUsedPacket"),
        (0x03d, "CSSelectCharacterPacket"),
        (0x03e, "CSRequestSysInstanceIndexPacket"),
        (0x03f, "CSNaviTeleportPacket"),
        (0x040, "CSRepairPetItemsPacket"),
        (0x041, "CSSendUserMusicPacket"),
        (0x043, "CSCompletedCinemaPacket"),
        (0x044, "CSBuyAaPointPacket"),
        (0x045, "CSNotifyInGameCompletedPacket"),
        (0x046, "CSReportSpammerPacket"),
        (0x047, "CSEndPortalInteractionPacket"),
        (0x048, "CSPremiumServiceMsgPacket"),
        (0x049, "CSJoinUserChatChannelPacket"),
        (0x04b, "CSCreateShipyardPacket"),
        (0x04d, "CSSkillControllerStatePacket"),
        (0x04e, "CSEditorGameModePacket"),
        (0x04f, "CSCreateHousePacket"),
        (0x051, "CSSaveTutorialPacket"),
        (0x053, "CSRequestMusicNotesPacket"),
        (0x054, "CSSaveUIDataPacket"),
        (0x055, "CSSendNationMemberCountListPacket"),
        (0x056, "CSPickBuffInstantGamePacket"),
        (0x057, "CSDeleteAbilitySetPacket"),
        (0x058, "CSSwapCofferItemsPacket"),
        (0x059, "CSExpeditionApplicantRejectPacket"),
        (0x05a, "CSRotateHousePacket"),
        (0x05c, "CSChangeSlaveEquipmentPacket"),
        (0x05d, "CSChangeMateNamePacket"),
        (0x05e, "CSCreateSkillControllerPacket"),
        (0x05f, "CSReplyInviteJuryPacket"),
        (0x060, "CSQuestStartWithParamPacket"),
        (0x061, "CSRequestTodayAssignmentPacket"),
        (0x063, "CSLootCloseBagPacket"),
        (0x064, "CSDetachFromDoodadPacket"),
        (0x066, "CSTakeAllAttachmentItemPacket"),
        (0x067, "CSAppliedToInstantGamePacket"),
        (0x068, "CSGetResidentDescPacket"),
        (0x069, "CSConstructHouseTaxPacket"),
        (0x06a, "CSRepairSlaveItemsPacket"),
        (0x06b, "CSSwapItemsPacket"),
        (0x06c, "CSPayChargeMoneyPacket"),
        (0x06d, "CSAddFriendPacket"),
        (0x06e, "CSAuctionBidPacket"),
        (0x070, "CSSellBackpackGoodsPacket"),
        (0x071, "CSReturnMailPacket"),
        (0x072, "CSTeamAcceptOwnerOfferPacket"),
        (0x073, "CSInviteToTeamPacket"),
        (0x074, "CSQuestTalkMadePacket"),
        (0x075, "CSReplyToJoinTeamPacket"),
        (0x076, "CSUnhangPacket"),
        (0x077, "CSSetLpManageCharacterPacket"),
        (0x078, "CSRemoveMatePacket"),
        (0x079, "CSSendRelationFriendPacket"),
        (0x07a, "CSFactionImmigrateToOriginPacket"),
        (0x07b, "CSDeletePortalPacket"),
        (0x07d, "CSUpdateExploredRegionPacket"),
        (0x07e, "CSFactionSetExpeditionLevelUpPacket"),
        (0x07f, "CSUseBlessUthstinInitStatsPacket"),
        (0x080, "CSCancelCharacterDeletePacket"),
        (0x081, "CSGetRankerInformationPacket"),
        (0x082, "CSBuyItemsPacket"),
        (0x083, "CSRequestJuryWaitingNumberPacket"),
        (0x084, "CSHeroCandidateListPacket"),
        (0x085, "CSNaviOpenBountyPacket"),
        (0x086, "CSLearnBuffPacket"),
        (0x087, "CSLearnSkillPacket"),
        (0x088, "CSExecuteCraftPacket"),
        (0x089, "CSSpawnCharacter2Packet"),
        (0x08a, "CSActivateHeirSkillPacket"),
        (0x08b, "CSGetExpeditionMyRecruitmentsPacket"),
        (0x08c, "CSReadMailPacket"),
        (0x08e, "CSDominionUpdateTaxRatePacket"),
        (0x08f, "CSSellHouseCancelPacket"),
        (0x090, "CSHgResponsePacket"),
        (0x091, "CSSetOverHeadMarkerPacket"),
        (0x092, "CSListMailPacket"),
        (0x093, "CSLeaveWorldPacket"),
        (0x094, "CSAesXorKeyPacket"),
        (0x095, "CSListMailContinuePacket"),
        (0x096, "CSCannotStartTradePacket"),
        (0x097, "CSExpandExpertPacket"),
        (0x098, "CSCheckSecondPassPacket"),
        (0x099, "CSTrialReportBadUserPacket"),
        (0x09a, "CSDeleteCharacterPacket"),
        (0x09b, "CSJoinTrialAudiencePacket"),
        (0x09c, "CSExpeditionRecruitmentDeletePacket"),
        (0x09d, "CSFactionImmigrationInvitePacket"),
        (0x09e, "CSTakeScheduleItemPacket"),
        (0x09f, "CSSendMailPacket"),
        (0x0a1, "CSExpeditionRecruitmentAddPacket"),
        (0x0a2, "CSAnswerBotCheckPacket"),
        (0x0a3, "CSChangeNationOwnerPacket"),
        (0x0a4, "CSActiveWeaponChangedPacket"),
        (0x0a5, "CSBattlefieldPickshipPacket"),
        (0x0a6, "off_39CFB1AC"),
        (0x0a7, "CSInteractNPCPacket"),
        (0x0a8, "CSRestartMainQuestPacket"),
        (0x0a9, "CSStopLootingPacket"),
        (0x0aa, "CSFactionCheckExpeditionExpNextDayPacket"),
        (0x0ab, "CSICSMoneyRequestPacket"),
        (0x0ac, "CSExpeditionInvitePacket"),
        (0x0ae, "CSBeautyShopDataPacket"),
        (0x0af, "CSHgResponse_05_Packet"),
        (0x0b0, "CSDecorateHousePacket"),
        (0x0b1, "CSClearSecondPassPacket"),
        (0x0b2, "CSHeroAbstainPacket"),
        (0x0b4, "off_39D37D88"),
        (0x0b5, "CSExpeditionCreatePacket"),
        (0x0b7, "CSFamilyInviteMemberPacket"),
        (0x0b8, "CSCreateCharacterPacket"),
        (0x0ba, "CSLootOpenBagPacket"),
        (0x0bc, "CSMountMatePacket"),
        (0x0bd, "CSDespawnSlavePacket"),
        (0x0be, "CSSendNationInfoGetPacket"),
        (0x0bf, "CSIdleStatusPacket"),
        (0x0c0, "CSJoinInstantGamePacket"),
        (0x0c1, "CSCofferInteractionPacket"),
        (0x0c2, "CSSetLogicDoodadPacket"),
        (0x0c3, "CSChangeClientNpcTargetPacket"),
        (0x0c4, "CSRemoveClientNpcPacket"),
        (0x0c5, "CSEnteredInstantGameWorldPacket"),
        (0x0c7, "off_39D3CD18"),
        (0x0c8, "CSChangeHousePermissionPacket"),
        (0x0c9, "off_39D3CD50"),
        (0x0ca, "CSExpeditionRenamePacket"),
        (0x0cb, "CSTakedownItemPacket"),
        (0x0cc, "CSFactionSetExpeditionMotdPacket"),
        (0x0cd, "CSResidentFireNuonsArrowPacket"),
        (0x0ce, "CSICSGoodsListRequestPacket"),
        (0x0cf, "CSFamilyChangeMemberRolePacket"),
        (0x0d0, "CSBroadcastVisualOptionPacket"),
        (0x0d1, "CSStartTradePacket"),
        (0x0d2, "CSRollDicePacket"),
        (0x0d3, "CSJurySentencePacket"),
        (0x0d5, "CSCriminalLockedPacket"),
        (0x0d7, "CSSaveAbilitySetPacket"),
        (0x0d8, "CSDeleteFriendPacket"),
        (0x0d9, "CSChangeDoodadDataPacket"),
        (0x0da, "CSRemoveBuffPacket"),
        (0x0db, "CSConvertItemLookPacket"),
        (0x0dc, "CSSplitCofferItemPacket"),
        (0x0dd, "CSLootDicePacket"),
        (0x0de, "CSRequestHouseTaxPacket"),
        (0x0df, "CSPutupTradeItemPacket"),
        (0x0e0, "CSInteractNPCEndPacket"),
        (0x0e1, "CSBlessUthstinApplyStatsPacket"),
        (0x0e2, "CSNationGetNationNamePacket"),
        (0x0e3, "CSListSoldItemPacket"),
        (0x0e4, "CSThisTimeUnpackPacket"),
        (0x0e5, "CSApplyToInstantGamePacket"),
        (0x0e7, "CSChangeHouseNamePacket"),
        (0x0e8, "CSAuctionSearchSoldRecordPacket"),
        (0x0e9, "CSExpeditionBeginnerJoinPacket"),
        (0x0ea, "CSAuctionMyBidListPacket"),
        (0x0ec, "CSICSBuyGoodRequestPacket"),
        (0x0ed, "CSDismissTeamPacket"),
        (0x0ee, "CSRequestSetBountyPacket"),
        (0x0ef, "CSHeroRequestRankDataPacket"),
        (0x0f0, "CSResurrectCharacterPacket"),
        (0x0f1, "CSHeroRankingListPacket"),
        (0x0f2, "CSExpeditionApplicantAddPacket"),
        (0x0f3, "CSResetHeirSkillPacket"),
        (0x0f5, "CSKickTeamMemberPacket"),
        (0x0f6, "CSNotifySubZonePacket"),
        (0x0f8, "CSBroadcastOpenEquipInfoPacket"),
        (0x0f9, "CSEnprotectStubCallResponsePacket"),
        (0x0fa, "CSLeaveTrialAudiencePacket"),
        (0x0fb, "CSSecurityReportPacket"),
        (0x0fc, "CSQuitResponsePacket"),
        (0x0fd, "CSFactionGetDeclarationMoneyPacket"),
        (0x0fe, "CSMoveUnitPacket"),
        (0x101, "CSDiscardSlavePacket"),
        (0x104, "CSSellItemsPacket"),
        (0x105, "CSStartQuestContextPacket"),
        (0x106, "CSICSMenuListRequestPacket"),
        (0x107, "CSPauseUserMusicPacket"),
        (0x108, "CSNotifyInGamePacket"),
        (0x109, "CSInviteAreaToTeamPacket"),
        (0x10a, "CSSwapAbilityPacket"),
        (0x10b, "CSCreateDoodadPacket"),
        (0x10c, "CSAuctionCancelPacket"),
        (0x10d, "CSSplitBagItemPacket"),
        (0x10e, "CSExpeditionSummonReplyPacket"),
        (0x10f, "CSIndunDirectTelPacket"),
        (0x110, "CSChangeLootingRulePacket"),
        (0x111, "CSStartedCinemaPacket"),
        (0x112, "CSStopCastingPacket"),
        (0x113, "CSSaveUserMusicNotesPacket"),
        (0x114, "CSCancelLeaveWorldPacket"),
        (0x115, "CSFamilySetContentPacket"),
        (0x117, "CSPerpayHouseTaxPacket"),
        (0x118, "CSRequestSecondPassKeyTablesPacket"),
        (0x119, "CSFireCastingSkillPacket"),
        (0x11a, "CSRequestCharacterBriefPacket"),
        (0x11b, "CSSelectHighAbilityPacket"),
        (0x11c, "CSStartInteractionPacket"),
        (0x11d, "off_39D02CF0"),
        (0x11e, "CSExpeditionLeavePacket"),
        (0x11f, "CSFactionKickToOriginPacket"),
        (0x120, "CSCreateSecondPassPacket"),
        (0x121, "CSAddReputationPacket"),
        (0x122, "CSRequestSpecialtyCurrentPacket"),
        (0x123, "CSHeirLevelUpPacket"),
        (0x124, "CSConvertItemLook2Packet"),
        (0x126, "CSRefreshResidentMembersPacket"),
        (0x127, "CSCancelSensitiveOperationVerifyPacket"),
        (0x129, "CSDowngradeExpertLimitPacket"),
        (0x12b, "CSDeleteBlockedUserPacket"),
        (0x12c, "CSSpawnCharacterPacket"),
        (0x12d, "CSTurretStatePacket"),
        (0x12e, "CSMakeTeamOwnerPacket"),
        (0x130, "CSSelectInteractionExPacket"),
        (0x131, "CSUnitAttachedPacket"),
        (0x132, "CSJuryEndTestimonyPacket"),
        (0x133, "CSInteractGimmickPacket"),
        (0x134, "CSFamilyChangeTitlePacket"),
        (0x136, "CSAuctionPostPacket"),
        (0x137, "CSFamilyKickPacket"),
        (0x138, "CSRequestRankerAppearancePacket"),
        (0x139, "CSJurySummonedPacket"),
        (0x13b, "CSSendRelationVotePacket"),
        (0x13c, "CSRankCharacterPacket"),
        (0x13d, "CSCancelTrialPacket"),
        (0x13e, "CSCancelInstantGamePacket"),
        (0x140, "CSExpressEmotionPacket"),
        (0x141, "CSExpeditionChangeMemberRolePacket"),
        (0x142, "CSItemUnsecurePacket"),
        (0x143, "CSDeleteMailPacket"),
        (0x145, "CSSpecialtyRatioPacket"),
        (0x146, "CSRepairSingleEquipmentPacket"),
        (0x147, "CSExpeditionChangeOwnerPacket"),
        (0x148, "CSFactionIssuanceOfMobilizationOrderPacket"),
        (0x149, "CSUseTeleportPacket"),
        (0x14b, "CSRequestCommonFarmListPacket"),
        (0x14d, "CSTradeOkPacket"),
        (0x14e, "off_39CFC260"),
        (0x150, "CSDestroyItemPacket"),
        (0x151, "CSRequestGameEventInfoPacket"),
        (0x152, "CSDestroySlavePacket"),
        (0x153, "CSAskRiskyTeamActionPacket"),
        (0x154, "CSReportSpamPacket"),
        (0x155, "CSTrialRequestBadUserListPacket"),
        (0x156, "CSEditCharacterPacket"),
        (0x157, "CSDominionUpdateNationalTaxRatePacket"),
        (0x158, "CSScEnterWorldResponsePacket"),
        (0x159, "CSPutupTradeMoneyPacket"),
        (0x15a, "CSAuctionLowestPricePacket"),
        (0x15b, "CSRepresentCharacterPacket"),
        (0x15c, "CSChangeMateTargetPacket"),
        (0x15d, "CSLeaveTeamPacket"),
        (0x15e, "CSRequestTencentFatigueInfoPacket"),
        (0x161, "CSReplyImprisonOrTrialPacket"),
        (0x162, "CSCleanupLogicLinkPacket"),
        (0x163, "CSEquipmentsSecurePacket"),
        (0x164, "CSFactionImmigrationInviteReplyPacket"),
        (0x166, "CSLeaveBeautyShopPacket"),
        (0x167, "CSRefreshBotCheckInfoPacket"),
        (0x168, "CSUsePortalPacket"),
        (0x16b, "CSSendExpeditionImmigrationListPacket"),
        (0x16c, "CSTakeAttachmentMoneyPacket"),
        (0x16d, "CSChangeMateUserStatePacket"),
        (0x16e, "CSChangeTargetPacket"),
        (0x16f, "CSAllowRecoverPacket"),
        (0x170, "CSCharacterConnectionRestrictPacket"),
        (0x171, "CSPremiumServiceBuyPacket"),
        (0x172, "off_39D51920"),
        (0x173, "CSDemoCharResetPacket"),
        (0x175, "CSRepairAllEquipmentsPacket"),
        (0x176, "CSTakeAttachmentItemPacket"),
        (0x177, "CSUpgradeExpertLimitPacket"),
        (0x178, "CSSellHousePacket"),
        (0x179, "CSExpeditionApplicantDeletePacket"),
        (0x17a, "CSNaviOpenPortalPacket"),
        (0x17b, "CSDepositMoneyPacket"),
        (0x17c, "CSEquipmentsUnsecurePacket"),
        (0x17d, "CSUseBlessUthstinExtendMaxStatsPacket"),
        (0x17e, "CSUpdateActionSlotPacket"),
        (0x17f, "off_39CFDBC4"),
        (0x180, "CSOpenExpeditionImmigrationRequestPacket"),
        (0x181, "CSUnMountMatePacket"),
        (0x183, "CSInstantTimePacket"),
        (0x184, "CSExpandSlotsPacket"),
        (0x185, "CSFactionCancelProtectionPacket"),
        (0x186, "off_39D31BFC"),
        (0x187, "CSBeautyShopBypassPacket"),
        (0x188, "CSChangeMateEquipmentPacket"),
        (0x189, "CSExpeditionSummonPacket"),
        (0x18a, "CSCompleteQuestContextPacket"),
        (0x18c, "CSRankSnapshotPacket"),
        (0x18d, "CSUpdateBountyPacket"),
        (0x18e, "CSBoardingTransferPacket"),
        (0x18f, "CSRefreshInCharacterListPacket"),
        (0x190, "off_39D39A8C"),
        (0x191, "CSSendChatMessagePacket"),
        (0x193, "CSFamilyReplyInvitationPacket"),
        (0x194, "CSMoveTeamMemberPacket"),
        (0x195, "CSInstanceLoadedPacket"),
        (0x196, "CSStoppedCinema"),
        (0x197, "CSSkipFinalStatementPacket"),
        (0x198, "CSItemSecurePacket"),
        (0x199, "CSPremiumServiceListPacket"),
        (0x19a, "CSRequesthousingtradelistPacket"),
        (0x19b, "CSFactionMobilizationOrderPacket"),
        (0x19c, "off_39D51914"),
        (0x19d, "off_39D1439C"),
        (0x19f, "CSRequestSkipClientDrivenIndunPacket"),
        (0x1a0, "CSBlessUthstinUseApplyStatsItemPacket"),
        (0x1a1, "CSFactionSetMyExpeditionInterestPacket"),
        (0x1a2, "off_39D36DE0"),
        (0x1a3, "CSDeclareExpeditionWarPacket"),
        (0x1a4, "CSStartSkillPacket"),
        (0x1a5, "CSCheckDemoModePacket"),
        (0x1a6, "off_39D14270"),
        (
            0x1a7,
            "CSRequestPermissionToPlayCinemaForDirectingModePacket",
        ),
        (0x1a8, "CSGetResidentZoneListPacket"),
        (0x1a9, "CSGetSiegeAuctionBidCurrencyPacket"),
        (0x1aa, "CSExpeditionChangeRolePolicyPacket"),
        (0x1ac, "CSProtectSensitiveOperationPacket"),
        (0x1ad, "CSTransferTelescopeUnitsPacket"),
        (0x1ae, "CSLeaveChatChannelPacket"),
        (0x1af, "CSWithdrawMoneyPacket"),
        (0x1b1, "off_39D39A80"),
        (0x1b3, "CSResetSkillsPacket"),
        (0x1b4, "CSBagHandleSelectiveItemsPacket"),
        (0x1b5, "CSChangeAppellationPacket"),
        (0x1b6, "CSSendNationInfoSetPacket"),
        (0x1b7, "CSFactionGetExpeditionWarHistoryPacket"),
        (0x1b8, "CSCanStartTradePacket"),
        (0x1b9, "CSSetForceAttackPacket"),
        (0x1ba, "CSBindSlavePacket"),
        (0x1bb, "CSRequestUIDataPacket"),
        (0x1bc, "CSHeroVotingPacket"),
        (0xfff, "CSGameGuardPacket"),
    ];
}

/// `SCOffsets`
pub mod sc {
    pub const X2EnterWorldResponsePacket: u16 = 0x000;
    pub const SCHackGuardRetAddrsRequestPacket: u16 = 0x1a0;
    pub const SCAccountInfoPacket: u16 = 0x1f9;
    pub const SCTrionConfigPacket: u16 = 0x08a;
    pub const SCAccountAttributeConfigPacket: u16 = 0x070;
    pub const SCLevelRestrictionConfigPacket: u16 = 0x263;
    pub const SCTaxItemConfigPacket: u16 = 0x0b8;
    pub const SCInGameShopConfigPacket: u16 = 0x14f;
    pub const SCGameRuleConfigPacket: u16 = 0x279;
    pub const SCProtectFactionPacket: u16 = 0x288;
    pub const SCTaxItemConfig2Packet: u16 = 0x229;
    pub const SCInitialConfigPacket: u16 = 0x03d;
    pub const SCGameGuardPacket: u16 = 0xfff;
    pub const SCEnterWorldResponsePacket: u16 = 0x000;
    pub const SCReconnectAuthPacket: u16 = 0x13a;
    pub const SCPrepareLeaveWorldPacket: u16 = 0x092;
    pub const SCLeaveWorldGrantedPacket: u16 = 0x1f7;
    pub const SCLeaveWorldCanceledPacket: u16 = 0x20d;
    pub const SCWorldQueuePacket: u16 = 0x1d3;
    pub const SCDepartureServerGrantedPacket: u16 = 0x223;
    pub const SCSystemFactionListPacket: u16 = 0x296;
    pub const SCExpeditionListPacket: u16 = 0x212;
    pub const SCNationMemberListPacket: u16 = 0x246;
    pub const SCExpeditionRolePolicyListPacket: u16 = 0x1aa;
    pub const SCExpeditionRolePolicyChangedPacket: u16 = 0x123;
    pub const SCExpeditionMemberRoleChangedPacket: u16 = 0x177;
    pub const SCExpeditionOwnerChangedPacket: u16 = 0x15f;
    pub const SCExpeditionShowRenameUIPacket: u16 = 0x044;
    pub const SCFactionRenamedPacket: u16 = 0x2bf;
    pub const SCFactionRetryRenamePacket: u16 = 0x221;
    pub const SCFactionRenameFailedPacket: u16 = 0x27e;
    pub const SCExpeditionCreatedPacket: u16 = 0x1ab;
    pub const SCExpeditionSponsorChangedPacket: u16 = 0x101;
    pub const SCExpeditionDismissedPacket: u16 = 0x15e;
    pub const SCExpeditionWarStatePacket: u16 = 0x1da;
    pub const SCExpeditionWarDeclarationMoneyPacket: u16 = 0x04b;
    pub const SCExpeditionWarKillScorePacket: u16 = 0x0ce;
    pub const SCExpeditionWarHistoriesPacket: u16 = 0x03b;
    pub const SCExpdWarHistoriesPacket: u16 = 0x02a;
    pub const SCNotifyExpeditionWarResultPacket: u16 = 0x0e2;
    pub const SCExpeditionRejoinFailPacket: u16 = 0x0be;
    pub const SCDeclarationFailureReasonPacket: u16 = 0x116;
    pub const SCSetExpeditionProtectDatePacket: u16 = 0x068;
    pub const SCFactionFriendshipChangedPacket: u16 = 0x143;
    pub const SCExpeditionInvitationPacket: u16 = 0x20b;
    pub const SCUnitFactionChangedPacket: u16 = 0x1ad;
    pub const SCUnitExpeditionChangedPacket: u16 = 0x21b;
    pub const SCExpeditionMemberListPacket: u16 = 0x141;
    pub const SCExpeditionMemberListEndPacket: u16 = 0x2bd;
    pub const SCExpeditionMemberStatusChangedPacket: u16 = 0x250;
    pub const SCFactionOwnerChangedPacket: u16 = 0x213;
    pub const SCExpeditionImmigrationListPacket: u16 = 0x125;
    pub const SCExpeditionDescReceivedPacket: u16 = 0x260;
    pub const SCExpeditionExpAddReceivedPacket: u16 = 0x146;
    pub const SCNationMemberCountListPacket: u16 = 0x230;
    pub const SCNationRelationVotePacket: u16 = 0x0dd;
    pub const SCNationInfoSetPacket: u16 = 0x1a1;
    pub const SCNationInfoGetPacket: u16 = 0x257;
    pub const SCNationRelationSetGmPacket: u16 = 0x197;
    pub const SCNationMemberAddPacket: u16 = 0x1ca;
    pub const SCNationMemberRemovePacket: u16 = 0x0e7;
    pub const SCNationMemberStateChangePacket: u16 = 0x022;
    pub const SCExpeditionImmgrationPacket: u16 = 0x199;
    pub const SCExpeditionImmgrationRequestPacket: u16 = 0x27d;
    pub const SCExpeditionImmgrationCancelPacket: u16 = 0x14a;
    pub const SCFamilyInvitationPacket: u16 = 0x052;
    pub const SCFamilyRemovedPacket: u16 = 0x1e7;
    pub const SCFamilyMemberRemovedPacket: u16 = 0x2c6;
    pub const SCFamilyOwnerChangedPacket: u16 = 0x1e5;
    pub const SCFamilyTitleChangedPacket: u16 = 0x0c3;
    pub const SCFamilyMemberNameChangedPacket: u16 = 0x0ee;
    pub const SCFamilyTitlePacket: u16 = 0x291;
    pub const SCFamilyMemberOnlinePacket: u16 = 0x10a;
    pub const SCFamilyChangeMemberRolePacket: u16 = 0x09c;
    pub const SCFamilyChangeMemberLevelPacket: u16 = 0x0d6;
    pub const SCFamilyInfoSetPacket: u16 = 0x056;
    pub const SCFamilyExpChangeNotifyPacket: u16 = 0x091;
    pub const SCFamilyNameChangeNotifyPacket: u16 = 0x129;
    pub const SCCharacterDeletedPacket: u16 = 0x2a7;
    pub const SCCharacterCreationFailedPacket: u16 = 0x256;
    pub const SCRaceCongestionPacket: u16 = 0x05c;
    pub const SCCheckRaceCongestionResponsePacket: u16 = 0x2a4;
    pub const SCCharacterInvenInitPacket: u16 = 0x063;
    pub const SCCharacterInvenContentsPacket: u16 = 0x1c7;
    pub const SCNotifyResurrectionPacket: u16 = 0x138;
    pub const SCCharacterResurrectedPacket: u16 = 0x07a;
    pub const SCForceAttackSetPacket: u16 = 0x0e6;
    pub const SCBmPointPacket: u16 = 0x055;
    pub const SCAddActionPointPacket: u16 = 0x217;
    pub const SCExpertLimitModifiedPacket: u16 = 0x13c;
    pub const SCExpertExpandedPacket: u16 = 0x06a;
    pub const SCResponseCombatUnitsPacket: u16 = 0x158;
    pub const SCUccCheckecPacket: u16 = 0x009;
    pub const SCSlaveCreatedPacket: u16 = 0x083;
    pub const SCSlaveRemovedPacket: u16 = 0x255;
    pub const SCSlaveDespawnPacket: u16 = 0x1b6;
    pub const SCSlaveBoundPacket: u16 = 0x021;
    pub const SCMySlavePacket: u16 = 0x26e;
    pub const SCEscapeSlavePacket: u16 = 0x124;
    pub const SCSlaveEquipmentExpiredPacket: u16 = 0x25c;
    pub const SCSlaveEquipmentFlagsChangedPacket: u16 = 0x2d3;
    pub const SCUnitsRemovedPacket: u16 = 0x2cf;
    pub const SCSetUnitOfflinePacket: u16 = 0x07e;
    pub const SCFollowAskPacket: u16 = 0x25a;
    pub const SCFollowRespPacket: u16 = 0x15a;
    pub const SCSkillControllerStatePacket: u16 = 0x21c;
    pub const SCActiveWeaponChangedPacket: u16 = 0x1cf;
    pub const SCUnitNameChangedPacket: u16 = 0x06b;
    pub const SCUnitDeathPacket: u16 = 0x053;
    pub const SCUnitTeleportPacket: u16 = 0x157;
    pub const SCBlinkUnitPacket: u16 = 0x155;
    pub const SCUnitAttachedPacket: u16 = 0x29e;
    pub const SCUnitDetachedPacket: u16 = 0x2aa;
    pub const SCUnitInvisiblePacket: u16 = 0x050;
    pub const SCUnitFlyingStateChangedPacket: u16 = 0x017;
    pub const SCTargetChangedPacket: u16 = 0x261;
    pub const SCUnitEquipmentsRndAttrUnitModifierAvtivateChangedPacket: u16 = 0x2d4;
    pub const SCUnitEquipmentIdsPacket: u16 = 0x1c5;
    pub const SCSplitCofferItemResultPacket: u16 = 0x198;
    pub const SCSyncItemLifespanPacket: u16 = 0x2d5;
    pub const SCSpecialtyRatioPacket: u16 = 0x06e;
    pub const SCSpecialtyGoodsPacket: u16 = 0x06e;
    pub const SCSpecialtyRecordsPacket: u16 = 0x271;
    pub const SCSpecialtyEventMsgPacket: u16 = 0x281;
    pub const SCSocketingResultPacket: u16 = 0x09e;
    pub const SCEnchantMagicalResultPacket: u16 = 0x121;
    pub const SCRefurbishmentResultPacket: u16 = 0x1f1;
    pub const SCScaleEnchantBroadcastPacket: u16 = 0x08f;
    pub const SCItemSmeltingResultPacket: u16 = 0x131;
    pub const SCSkillStartedPacket: u16 = 0x1db;
    pub const SCSkillFiredPacket: u16 = 0x11b;
    pub const SCSkillEndedPacket: u16 = 0x1bc;
    pub const SCSkillStoppedPacket: u16 = 0x2ab;
    pub const SCCastingStoppedPacket: u16 = 0x2ae;
    pub const SCCastingDelayedPacket: u16 = 0x1f6;
    pub const SCUnitDamagedPacket: u16 = 0x0e9;
    pub const SCUnitHealedPacket: u16 = 0x235;
    pub const SCBuffStatePacket: u16 = 0x04e;
    pub const SCBuffCreatedPacket: u16 = 0x1ee;
    pub const SCBuffRemovedPacket: u16 = 0x175;
    pub const SCGlideBuffRemovedPacket: u16 = 0x17f;
    pub const SCBuffUpdatedPacket: u16 = 0x12b;
    pub const SCUnitPointsPacket: u16 = 0x12e;
    pub const SCCombatEngagedPacket: u16 = 0x254;
    pub const SCCombatClearedPacket: u16 = 0x180;
    pub const SCCombatFirstHitPacket: u16 = 0x0cd;
    pub const SCDumpCombatStatPacket: u16 = 0x2cb;
    pub const SCDuelChallengedPacket: u16 = 0x0bd;
    pub const SCDuelStartCountdownPacket: u16 = 0x184;
    pub const SCDuelStartedPacket: u16 = 0x100;
    pub const SCDuelEndedPacket: u16 = 0x22a;
    pub const SCDuelStatePacket: u16 = 0x193;
    pub const SCHouseBuildProgressPacket: u16 = 0x238;
    pub const SCHousePermissionChangedPacket: u16 = 0x156;
    pub const SCHouseDemolishedPacket: u16 = 0x2a0;
    pub const SCHouseRemovedPacket: u16 = 0x160;
    pub const SCHouseFarmPacket: u16 = 0x03a;
    pub const SCToggleHousingRecoverPacket: u16 = 0x090;
    pub const SCHouseResetForSalePacket: u16 = 0x0f7;
    pub const SCHouseSoldPacket: u16 = 0x1e4;
    pub const SCHouseOwnerNameChangedPacket: u16 = 0x1e1;
    pub const SCHouseRotatedPacket: u16 = 0x15b;
    pub const SCHousingDecoLimitExpandedPacket: u16 = 0x0a4;
    pub const SCJoinedChatChannelPacket: u16 = 0x222;
    pub const SCLeavedChatChannelPacket: u16 = 0x19c;
    pub const SCChatMessagePacket: u16 = 0x07c;
    pub const SCChatTokenPacket: u16 = 0x096;
    pub const SCNpcChatMessagePacket: u16 = 0x284;
    pub const SCReportedSpammerPacket: u16 = 0x098;
    pub const SCNoticeMessagePacket: u16 = 0x1a3;
    pub const SCChatFailedPacket: u16 = 0x2b2;
    pub const SCAskToJoinTeamPacket: u16 = 0x057;
    pub const SCAskToJoinTeamAreaPacket: u16 = 0x18d;
    pub const SCRejectedTeamPacket: u16 = 0x0f1;
    pub const SCLeavedTeamPacket: u16 = 0x103;
    pub const SCTeamDismissedPacket: u16 = 0x245;
    pub const SCTeamMemberJoinedPacket: u16 = 0x001;
    pub const SCTeamMemberLeavedPacket: u16 = 0x013;
    pub const SCTeamOwnerChangedPacket: u16 = 0x234;
    pub const SCTeamMemberRoleChangePacket: u16 = 0x173;
    pub const SCTeamBecameRaidteamPacket: u16 = 0x2d9;
    pub const SCTeamMemberMovedPacket: u16 = 0x0f4;
    pub const SCRefreshTeamMemberPacket: u16 = 0x152;
    pub const SCTeamRemoteMembersExPacket: u16 = 0x0c0;
    pub const SCTeamAreaInvitedPacket: u16 = 0x176;
    pub const SCOverHeadMarkerSetPacket: u16 = 0x1c2;
    pub const SCTeamPingPosPacket: u16 = 0x237;
    pub const SCTeamAckRiskyActionPacket: u16 = 0x04a;
    pub const SCTeamAskHandOverOwnerPacket: u16 = 0x2ac;
    pub const SCTeamAskAcceptOwnerOfferPacket: u16 = 0x047;
    pub const SCTeamHandOverOwnerOfferResultPacket: u16 = 0x115;
    pub const SCSiegeReinforcePacket: u16 = 0x026;
    pub const SCSiegeMemberPacket: u16 = 0x22f;
    pub const SCSiegeAlertPacket: u16 = 0x26b;
    pub const SCConflictZoneStatePacket: u16 = 0x283;
    pub const SCConflictZoneHonorPointSumPacket: u16 = 0x14d;
    pub const SCFestivalZoneStatePacket: u16 = 0x040;
    pub const SCTimeOfDayPacket: u16 = 0x008;
    pub const SCDetailedTimeOfDayPacket: u16 = 0x2c0;
    pub const SCNpcInteractionSkillListPacket: u16 = 0x10f;
    pub const SCNpcInteractionEndedByZonePacket: u16 = 0x059;
    pub const SCWorldInteractionSkillListPacket: u16 = 0x1a8;
    pub const SCCancelWorldInteractionPacket: u16 = 0x08e;
    pub const SCNpcInteractionStatusChangePacket: u16 = 0x049;
    pub const SCVegetationCutdowningPacket: u16 = 0x28d;
    pub const SCNpcFriendshipListPacket: u16 = 0x187;
    pub const SCNpcFriendshipChangedPacket: u16 = 0x19f;
    pub const SCCompletedQuestsPacket: u16 = 0x01f;
    pub const SCCraftItemNulockPacket: u16 = 0x242;
    pub const SCLootableStatePacket: u16 = 0x11a;
    pub const SCUnitLootingStatePacket: u16 = 0x1b9;
    pub const SCLootItemTookPacket: u16 = 0x2c9;
    pub const SCLootItemFailedPacket: u16 = 0x244;
    pub const SCLootDiceSummaryPacket: u16 = 0x29f;
    pub const SCExpChangedPacket: u16 = 0x0d1;
    pub const SCAbilityExpChangedPacket: u16 = 0x0ad;
    pub const SCRecoverableExpPacket: u16 = 0x13e;
    pub const SCMileageChangedPacket: u16 = 0x1ce;
    pub const SCLevelChangedPacket: u16 = 0x240;
    pub const SCBalanceLevelChangedPacket: u16 = 0x25b;
    pub const SCUnitModelPostureChangedPacket: u16 = 0x0b1;
    pub const SCSkillLearnedPacket: u16 = 0x262;
    pub const SCBuffLearnedPacket: u16 = 0x19b;
    pub const SCDoodadCompleteQuestPacket: u16 = 0x11c;
    pub const SCSkillsResetPacket: u16 = 0x0f3;
    pub const SCAbilitySwappedPacket: u16 = 0x0af;
    pub const SCSpecialAbilityLearnedPacket: u16 = 0x179;
    pub const SCAbilitySetUpdatedPacket: u16 = 0x106;
    pub const SCAbilitySetSlotCountUpdatedPacket: u16 = 0x13b;
    pub const SCErrorMsgPacket: u16 = 0x0fe;
    pub const SCDoodadRemovedPacket: u16 = 0x178;
    pub const SCDoodadChangedPacket: u16 = 0x03c;
    pub const SCDoodadPhaseChangedPacket: u16 = 0x061;
    pub const SCDoodadPuzzleScenePacket: u16 = 0x2c3;
    pub const SCDoodadSoundPacket: u16 = 0x172;
    pub const SCDoodadsRemovedPacket: u16 = 0x0eb;
    pub const SCDoodadOriginatorPacket: u16 = 0x2b0;
    pub const SCDoodadInteractionCallbackPacket: u16 = 0x1f2;
    pub const SCMineAmountPacket: u16 = 0x0d2;
    pub const SCMailFailedPacket: u16 = 0x0e5;
    pub const SCCountTotalMailPacket: u16 = 0x26f;
    pub const SCMailSentPacket: u16 = 0x066;
    pub const SCMailListPacket: u16 = 0x20a;
    pub const SCMailListEndPacket: u16 = 0x060;
    pub const SCMailReceiverOpenedPacket: u16 = 0x2a6;
    pub const SCMailAttachmentTakenPacket: u16 = 0x015;
    pub const SCMailDeletedPacket: u16 = 0x1ea;
    pub const SCSpamReportedPacket: u16 = 0x0cc;
    pub const SCMailReturnedPacket: u16 = 0x0d4;
    pub const SCMailStatusUpdatedPacket: u16 = 0x00c;
    pub const SCMailRemovedPacket: u16 = 0x0d7;
    pub const SCMateSpawnedPacket: u16 = 0x0cf;
    pub const SCMateEquipmentExpiredPacket: u16 = 0x251;
    pub const SCEmotionExpressedPacket: u16 = 0x095;
    pub const SCActionSlotsPacket: u16 = 0x0d8;
    pub const SCAuctionBidPacket: u16 = 0x264;
    pub const SCAuctionSoldRecordSearchedPacket: u16 = 0x075;
    pub const SCUnitTrackedPacket: u16 = 0x10e;
    pub const SCBombUpdatedPacket: u16 = 0x23c;
    pub const SCCombatTextPacket: u16 = 0x042;
    pub const SCSkillCooldownResetPacket: u16 = 0x0de;
    pub const SCPlotEndedPacket: u16 = 0x2b7;
    pub const SCPlotProcessingTimePacket: u16 = 0x169;
    pub const SCPlotCastingStoppedPacket: u16 = 0x133;
    pub const SCPlotChannelingStoppedPacket: u16 = 0x0a2;
    pub const SCEnvDamagePacket: u16 = 0x0fb;
    pub const SCSnowingEverywherePacket: u16 = 0x032;
    pub const SCDiceValuePacket: u16 = 0x243;
    pub const SCDiceBidRuleChangedPacket: u16 = 0x01c;
    pub const SCHungPacket: u16 = 0x1a2;
    pub const SCUnhungPacket: u16 = 0x14b;
    pub const SCAttachToDoodadPacket: u16 = 0x088;
    pub const SCDetachFromDoodadPacket: u16 = 0x27a;
    pub const SCPlaySequencePacket: u16 = 0x097;
    pub const SCGimmicksRemovedPacket: u16 = 0x202;
    pub const SCGimmickJointsBrokenPacket: u16 = 0x294;
    pub const SCGimmickResetJointsPacket: u16 = 0x227;
    pub const SCGimmickGraspedPacket: u16 = 0x265;
    pub const SCWorldRayCastingResultPacket: u16 = 0x24e;
    pub const SCUnitCollisionResultDebugPacket: u16 = 0x0ec;
    pub const SCWorldAimPointPacket: u16 = 0x174;
    pub const SCQuestContextFailedPacket: u16 = 0x0f0;
    pub const off_39D15098: u16 = 0x1d0;
    pub const SCQuestContextAcceptConditionalPacket: u16 = 0x139;
    pub const SCQuestContextCompletedPacket: u16 = 0x14c;
    pub const SCQuestContextResetPacket: u16 = 0x1b7;
    pub const SCDoodadPhaseMsgPacket: u16 = 0x073;
    pub const SCQuestRewardedByMailPacket: u16 = 0x01b;
    pub const SCQuestListPacket: u16 = 0x27c;
    pub const SCQuestMailSentPacket: u16 = 0x012;
    pub const SCScheduleItemSentPacket: u16 = 0x105;
    pub const SCGmDumpEquipmentPacket: u16 = 0x154;
    pub const SCGmDumpInventoryPacket: u16 = 0x149;
    pub const SCGmDumpCompletedQuestsPacket: u16 = 0x1e2;
    pub const SCGmDumpItemGradeEnchantRatioPacket: u16 = 0x0f5;
    pub const SCGmDumpCharPacket: u16 = 0x2a3;
    pub const SCGmDumpCharProfilePacket: u16 = 0x2a1;
    pub const SCGmDumpAppellationPacket: u16 = 0x18f;
    pub const SCGmDumpAchievementPacket: u16 = 0x1ec;
    pub const SCGmDumpGamePointPacket: u16 = 0x00f;
    pub const SCGmDumpPStatPacket: u16 = 0x29a;
    pub const SCGmDumpRecordPacket: u16 = 0x26c;
    pub const SCGmDumpRestrictInfoPacket: u16 = 0x147;
    pub const SCGmDumpSkillsPacket: u16 = 0x1b1;
    pub const SCGmDumpSubStatPacket: u16 = 0x2b1;
    pub const SCGmDumpReturnDistrictPacket: u16 = 0x1d2;
    pub const SCGmDumpDailyResetPacket: u16 = 0x0ae;
    pub const SCGmDumpGuidActionSlotPacket: u16 = 0x02c;
    pub const SCGmDumpGuidPacket: u16 = 0x16a;
    pub const SCGmDumpBuyCodePacket: u16 = 0x292;
    pub const off_39D151DC: u16 = 0x06f;
    pub const SCKickedPacket: u16 = 0x0e3;
    pub const SCAccountWarnedPacket: u16 = 0x1fd;
    pub const SCAccountWarnedCodePacket: u16 = 0x062;
    pub const SCAboxTeleportPacket: u16 = 0x09a;
    pub const SCPortalDeletedPacket: u16 = 0x0b5;
    pub const SCUnitPortalUsedPacket: u16 = 0x12a;
    pub const SCIncreasedFavoritePortalLimitPacket: u16 = 0x205;
    pub const SCSoundAreaEventPacket: u16 = 0x0c1;
    pub const SCAreaChatBubblePacket: u16 = 0x1e3;
    pub const SCChatBubblePacket: u16 = 0x19e;
    pub const SCAreaTeamMsgPacket: u16 = 0x132;
    pub const SCAppellationChangedPacket: u16 = 0x0a0;
    pub const off_39D15278: u16 = 0x073;
    pub const SCNuonsArrowMsgPacket: u16 = 0x118;
    pub const SCCooldownsPacket: u16 = 0x1df;
    pub const SCDoodadUccDataPacket: u16 = 0x18c;
    pub const SCUccCharacterNameLoadedPacket: u16 = 0x18e;
    pub const SCNaviTeleportPacket: u16 = 0x1bd;
    pub const SCTradeStartedPacket: u16 = 0x030;
    pub const SCCanStartTradePacket: u16 = 0x165;
    pub const SCCannotStartTradePacket: u16 = 0x01d;
    pub const SCTradeCanceledPacket: u16 = 0x0fa;
    pub const SCTradeItemPutupPacket: u16 = 0x05f;
    pub const SCTradeItemTookdownPacket: u16 = 0x0a6;
    pub const SCOtherTradeOkPacket: u16 = 0x13d;
    pub const SCTradeLockUpdatePacket: u16 = 0x2cd;
    pub const SCTowerDefListPacket: u16 = 0x06c;
    pub const SCTowerDefStartPacket: u16 = 0x04c;
    pub const SCTowerDefEndPacket: u16 = 0x16f;
    pub const SCTowerDefWaveStartPacket: u16 = 0x07d;
    pub const SCCrimeReportedPacket: u16 = 0x002;
    pub const SCCriminalArrestedPacket: u16 = 0x112;
    pub const SCAskImprisonOrTrialPacket: u16 = 0x273;
    pub const SCInviteJuryPacket: u16 = 0x272;
    pub const SCSummonJuryPacket: u16 = 0x126;
    pub const SCJuryBeSeatedPacket: u16 = 0x028;
    pub const SCSummonDefendantPacket: u16 = 0x025;
    pub const SCCrimeDataPacket: u16 = 0x004;
    pub const SCCrimeRecordsPacket: u16 = 0x0a9;
    pub const SCCrimeTrialStatsPacket: u16 = 0x206;
    pub const SCChangeTrialStatePacket: u16 = 0x018;
    pub const SCChangeJuryOkCountPacket: u16 = 0x153;
    pub const SCChangeJurySentenceCountPacket: u16 = 0x231;
    pub const SCTrialWaitStatusPacket: u16 = 0x135;
    pub const SCJuryWaitStatusPacket: u16 = 0x2bb;
    pub const SCRulingStatusPacket: u16 = 0x275;
    pub const SCRulingClosedPacket: u16 = 0x0e4;
    pub const SCAudienceJoinedPacket: u16 = 0x1cc;
    pub const SCAudienceLeftPacket: u16 = 0x137;
    pub const SCJuryWaitingNumberPacket: u16 = 0x02e;
    pub const SCTrialCancledPacket: u16 = 0x06d;
    pub const SCBotSuspectReportedPacket: u16 = 0x17c;
    pub const SCBotSuspectArrestedPacket: u16 = 0x04f;
    pub const SCSuspectGoingBotTrialPacket: u16 = 0x00e;
    pub const SCUnderWaterPacket: u16 = 0x064;
    pub const SCCharacterGamePointsPacket: u16 = 0x1ba;
    pub const SCGamePointInitedPacket: u16 = 0x200;
    pub const SCJuryPointChangedPacket: u16 = 0x2c1;
    pub const SCAppliedToInstantGamePacket: u16 = 0x185;
    pub const SCCancelInstantGamePacket: u16 = 0x0b0;
    pub const SCInviteToInstantGamePacket: u16 = 0x00b;
    pub const SCInstantGameJoinedPacket: u16 = 0x295;
    pub const SCInstantGameReadyPacket: u16 = 0x1f3;
    pub const SCInstantGameStartPacket: u16 = 0x094;
    pub const SCInstantGameUpdateTimePacket: u16 = 0x196;
    pub const SCInstantGameEndPacket: u16 = 0x151;
    pub const SCInstantGameRoundResultPacket: u16 = 0x0ac;
    pub const SCInstantGameScorePacket: u16 = 0x190;
    pub const SCInstantGameShipStatusPacket: u16 = 0x058;
    pub const SCInstantGameKillPacket: u16 = 0x2ad;
    pub const SCInstantGameKillstreakPacket: u16 = 0x23e;
    pub const SCInstantGameKillstreakResetPacket: u16 = 0x11f;
    pub const SCInstantGameUnearnedWinPacket: u16 = 0x171;
    pub const SCInstantGamePickShipCountPacket: u16 = 0x2b8;
    pub const SCProcessingInstancePacket: u16 = 0x162;
    pub const SCInstanceVisitCountsPacket: u16 = 0x007;
    pub const SCDailyResetPacket: u16 = 0x0f9;
    pub const SCInstanceVisitCountChangePacket: u16 = 0x1fb;
    pub const SCDelayedTaskOnInGameNotifyPacket: u16 = 0x01a;
    pub const SCAppellationsPacket: u16 = 0x2c5;
    pub const SCAppellationGainedPacket: u16 = 0x145;
    pub const off_39D155B4: u16 = 0x0a0;
    pub const SCTutorialSavedPacket: u16 = 0x0b3;
    pub const SCEmblemUploadedPacket: u16 = 0x082;
    pub const SCEmblemDownloadedPacket: u16 = 0x0fd;
    pub const SCDoodadUccStringPacket: u16 = 0x0a5;
    pub const SCSlaveStatusPacket: u16 = 0x188;
    pub const SCMateStatusPacket: u16 = 0x10b;
    pub const SCFriendsPacket: u16 = 0x0e8;
    pub const SCSearchListPacket: u16 = 0x253;
    pub const SCAddFriendPacket: u16 = 0x11e;
    pub const SCDeleteFriendPacket: u16 = 0x041;
    pub const SCFriendStatusChangedPacket: u16 = 0x189;
    pub const SCBlockedUsersPacket: u16 = 0x21d;
    pub const SCAddBlockedUserPacket: u16 = 0x27f;
    pub const SCDeleteBlockedUserPacket: u16 = 0x031;
    pub const SCCharacterRenamedPacket: u16 = 0x1a9;
    pub const SCUpdateBotCheckInfoPacket: u16 = 0x1b0;
    pub const SCItemUccChangedPacket: u16 = 0x12c;
    pub const SCShowQuestAreaPacket: u16 = 0x01e;
    pub const SCShowCommonFarmShapePacket: u16 = 0x241;
    pub const SCTelescopeToggledPacket: u16 = 0x0cb;
    pub const SCTransferTelescopeToggledPacket: u16 = 0x087;
    pub const SCBossTelescopeToggledPacket: u16 = 0x089;
    pub const SCSchoolOfFishFinderToggledPacket: u16 = 0x269;
    pub const SCDominionDeletedPacket: u16 = 0x299;
    pub const SCDominionOwnerChangedPacket: u16 = 0x12f;
    pub const SCDominionTaxratePacket: u16 = 0x1e9;
    pub const SCNationalTaxratePacket: u16 = 0x220;
    pub const SCNationalMonumentChangedPacket: u16 = 0x107;
    pub const SCDominionTaxChangedPacket: u16 = 0x079;
    pub const SCDominionNonPvpStartedPacket: u16 = 0x09b;
    pub const SCDominionNonPvpStoppedPacket: u16 = 0x2c4;
    pub const SCResidentMapPacket: u16 = 0x1c6;
    pub const SCResidentServicePointPacket: u16 = 0x225;
    pub const SCResidentBalanceInfoPacket: u16 = 0x239;
    pub const SCResidentInfoListPacket: u16 = 0x0c9;
    pub const SCResidentMemberInfoPacket: u16 = 0x29b;
    pub const SCFactionIndependencePacket: u16 = 0x22c;
    pub const SCFactionImmigrateInvitePacket: u16 = 0x1c9;
    pub const SCFactionImmigrateInviteResultPacket: u16 = 0x00a;
    pub const SCFactionImmigrateToOriginResultPacket: u16 = 0x24c;
    pub const SCFactionKickToOriginResultPacket: u16 = 0x119;
    pub const SCFactionDeclareHostileResultPacket: u16 = 0x150;
    pub const SCFactionRelationExpiredPacket: u16 = 0x28a;
    pub const SCFactionMobilizationOrderPacket: u16 = 0x1f5;
    pub const SCFactionMobilizationOrderSuccessPacket: u16 = 0x04d;
    pub const SCExpeditionRecruitmentsGetPacket: u16 = 0x120;
    pub const SCExpeditionRecruitmentAddPacket: u16 = 0x195;
    pub const SCExpeditionRecruitmentDelPacket: u16 = 0x21e;
    pub const SCExpeditionApplicantsGetPacket: u16 = 0x0b9;
    pub const SCExpeditionApplicantAddPacket: u16 = 0x0ab;
    pub const SCExpeditionApplicantDelPacket: u16 = 0x186;
    pub const SCExpeditionApplicantAcceptPacket: u16 = 0x1d8;
    pub const SCExpeditionApplicantRejectPacket: u16 = 0x0d5;
    pub const SCExpeditionApplicantResultPacket: u16 = 0x046;
    pub const SCExpeditionSummonGetPacket: u16 = 0x0ba;
    pub const SCExpeditionSummonPacket: u16 = 0x1c1;
    pub const SCShowDemoModeUiPacket: u16 = 0x19a;
    pub const SCResetDemoCharItemsPacket: u16 = 0x081;
    pub const SCResetDemoCharPacket: u16 = 0x16d;
    pub const SCResetDemoCharActionsPacket: u16 = 0x2a9;
    pub const SCLeftTimeNoticePacket: u16 = 0x20f;
    pub const SCAggroTargetChangedPacket: u16 = 0x1d9;
    pub const SCGameGuardRequestPacket: u16 = 0x05e;
    pub const off_39D1592C: u16 = 0x005;
    pub const SCReqBattleFieldPacket: u16 = 0x02f;
    pub const SCCraftFailedPacket: u16 = 0x22d;
    pub const SCUnitLocationPacket: u16 = 0x086;
    pub const SCRestrictInfoPacket: u16 = 0x0ea;
    pub const SCIsUnitInFarmPacket: u16 = 0x05b;
    pub const SCResponseUIDataPacket: u16 = 0x258;
    pub const SCUnitVisualOptionsPacket: u16 = 0x1de;
    pub const SCUnitOpenEquipInfoPacket: u16 = 0x144;
    pub const off_39D159A4: u16 = 0x003;
    pub const SCRefreshInCharacterListPacket: u16 = 0x003;
    pub const SCICSMenuListPacket: u16 = 0x285;
    pub const SCICSGoodListPacket: u16 = 0x274;
    pub const SCICSGoodsDetail: u16 = 0x0ff;
    pub const SCICSCheckTimePacket: u16 = 0x0e0;
    pub const SCICSBuyResultPacket: u16 = 0x093;
    pub const SCICSSyncGoods: u16 = 0x22e;
    pub const SCICSCashPointPacket: u16 = 0x209;
    pub const SCBountyListPacket: u16 = 0x067;
    pub const SCInviteCanceledPacket: u16 = 0x2af;
    pub const SCPlaySoundPacket: u16 = 0x1a7;
    pub const SCSendUserMusicPacket: u16 = 0x020;
    pub const SCUserNotesLoadedPacket: u16 = 0x28b;
    pub const SCPauseUserMusicPacket: u16 = 0x0f8;
    pub const SCEnsembleSuggestedPacket: u16 = 0x0b2;
    pub const off_39D15A64: u16 = 0x134;
    pub const SCGetSlotCountPacket: u16 = 0x266;
    pub const SCSecondPassSettedPacket: u16 = 0x08b;
    pub const SCSecondPassKeyTablesPacket: u16 = 0x0f2;
    pub const SCSecondPassCreatedPacket: u16 = 0x1ae;
    pub const SCSecondPassChangedPacket: u16 = 0x21a;
    pub const SCSecondPassCheckedPacket: u16 = 0x1d6;
    pub const SCSecondPassClearedPacket: u16 = 0x2a8;
    pub const SCSecondPassCheckOverFailedPacket: u16 = 0x0a1;
    pub const SCSecondPassAccountLockedPacket: u16 = 0x0b4;
    pub const SCSecondPassReservedClearTimePacket: u16 = 0x11d;
    pub const SCScheduleItemUpdatePacket: u16 = 0x136;
    pub const SCScheduledEventStartedPacket: u16 = 0x23d;
    pub const SCScheduledEventEndedPacket: u16 = 0x111;
    pub const SCMouldListPacket: u16 = 0x1ac;
    pub const SCMouldAskedPacket: u16 = 0x019;
    pub const SCMouldTakenPacket: u16 = 0x182;
    pub const SCSpecialtyCurrentPacket: u16 = 0x232;
    pub const SCUnitIdleStatusPacket: u16 = 0x17b;
    pub const SCRacingConditionPacket: u16 = 0x24b;
    pub const SCRacingStatePacket: u16 = 0x0ed;
    pub const SCRaceResultPacket: u16 = 0x233;
    pub const SCRankRewardMailPacket: u16 = 0x224;
    pub const off_39D15B84: u16 = 0x0d3;
    pub const off_39D15B90: u16 = 0x1e0;
    pub const off_39D15B9C: u16 = 0x104;
    pub const SCAchievementsPacket: u16 = 0x08c;
    pub const SCAchievementChangedPacket: u16 = 0x23a;
    pub const SCAchievementCompletedPacket: u16 = 0x0b6;
    pub const SCAchievementResetedPacket: u16 = 0x010;
    pub const SCAchievementItemSentPacket: u16 = 0x282;
    pub const SCTodayAssignmentItemSentPacket: u16 = 0x00d;
    pub const SCTodayAssignmentChangedPacket: u16 = 0x1a5;
    pub const SCTodayAssignmentGoalPacket: u16 = 0x1d5;
    pub const SCQuestNotifierInitPacket: u16 = 0x0da;
    pub const SCUpdatePremiumPointPacket: u16 = 0x278;
    pub const SCPremiumPointChangedPacket: u16 = 0x17a;
    pub const SCUnitGmModeChangedPacket: u16 = 0x117;
    pub const SCUnitPvPPointsChangedPacket: u16 = 0x19d;
    pub const SCRankAlarmPacket: u16 = 0x0f6;
    pub const SCICSExchangeRatioPacket: u16 = 0x293;
    pub const SCPremiumServiceListPacket: u16 = 0x1fa;
    pub const SCPremiumServiceBuyCountPacket: u16 = 0x074;
    pub const SCSysIndunStatPacket: u16 = 0x170;
    pub const SCSysIndunIndexPacket: u16 = 0x023;
    pub const SCProtectSensitiveOperationResultPacket: u16 = 0x17d;
    pub const SCSensitiveOperationVerifyUrlPacket: u16 = 0x1be;
    pub const SCSensitiveOperationVerifySuccessPacket: u16 = 0x140;
    pub const SCAntibotPunishPacket: u16 = 0x142;
    pub const SCTencentHealthCareMsgPacket: u16 = 0x10d;
    pub const SCAddCharacterPStatPacket: u16 = 0x201;
    pub const SCUnlockCurrencySlotPacket: u16 = 0x0c6;
    pub const SCMateEquipmentFlagsChangedPacket: u16 = 0x0bc;
    pub const SCStoreTradeFailedPacket: u16 = 0x036;
    pub const SCZoneFogMasksPacket: u16 = 0x1c3;
    pub const SCFogExploredBitsPacket: u16 = 0x1ed;
    pub const SCUpdatedSlaveSourceItemPacket: u16 = 0x03e;
    pub const SCRequestQuizPacket: u16 = 0x226;
    pub const SCWorldMessagePacket: u16 = 0x2b5;
    pub const SCAccountAttributeRemovedPacket: u16 = 0x10c;
    pub const SCIdleKickPacket: u16 = 0x159;
    pub const SCIndunDirectTelPacket: u16 = 0x23f;
    pub const SCWorldRestrictOwnerChangePacket: u16 = 0x1b3;
    pub const SCReputationChangedPacket: u16 = 0x1e6;
    pub const SCReputationRelationsPacket: u16 = 0x248;
    pub const SCReputationRelationChangedPacket: u16 = 0x18b;
    pub const SCHeroSeasonInfoPacket: u16 = 0x2c7;
    pub const SCHeroSeasonOffPacket: u16 = 0x1c8;
    pub const SCHeroScoreUpdatedPacket: u16 = 0x289;
    pub const SCHeroRankingListPacket: u16 = 0x014;
    pub const SCHeroCandidateListPacket: u16 = 0x228;
    pub const SCHeroCandidateNotificationPacket: u16 = 0x25e;
    pub const SCHeroListPacket: u16 = 0x078;
    pub const SCHeroVotingPacket: u16 = 0x011;
    pub const SCHeroEventStatePacket: u16 = 0x280;
    pub const SCHeroElectionMailPacket: u16 = 0x033;
    pub const SCHeroInfoDeletedPacket: u16 = 0x29d;
    pub const SCHeroInfoUpdatedPacket: u16 = 0x029;
    pub const SCHeroMobilizationOrderUpdatedPacket: u16 = 0x0a7;
    pub const SCRebuildHouseTaxInfo: u16 = 0x0d0;
    pub const SCIngameShopConfigPacket: u16 = 0x14f;
    pub const SCAuctionMoneyPacket: u16 = 0x1dc;
    pub const SCTenProtectStubCallPacket2: u16 = 0x045;
    pub const SCTenProtectStubCallPacket3: u16 = 0x14e;
    pub const SCTenProtectStubCallPacket4: u16 = 0x24d;
    pub const SCTenProtectStubCallPacket5: u16 = 0x05a;
    pub const SCTenprotectStubCall5Packet: u16 = 0x259;
    pub const SCRepresentCharacterPacket: u16 = 0x259;
    pub const SCRankerAppearance: u16 = 0x276;
    pub const SCAccountAttendancePacket: u16 = 0x298;
    pub const SCAccountAttendanceAddedPacket: u16 = 0x252;
    pub const SCNewDayStartPacket: u16 = 0x085;
    pub const SCAccountAttendanceRewardedPacket: u16 = 0x09f;
    pub const SCTrialBotReportedPacket: u16 = 0x1af;
    pub const SCCountTotalReportBadUser: u16 = 0x215;
    pub const SCReportBadUserDataPacket: u16 = 0x1ff;
    pub const SCPremiumBonusListPacket: u16 = 0x161;
    pub const SCRevenueSanctionPacket: u16 = 0x1f0;
    pub const SCSpamMailReportedPacket: u16 = 0x0c4;
    pub const SCMailForceOpenPacket: u16 = 0x130;
    pub const SCSpawnedMonitorNpcsPacket: u16 = 0x108;
    pub const SCMonitorNpcSpawnedPacket: u16 = 0x110;
    pub const SCEventInfoCountPacket: u16 = 0x1b2;
    pub const off_39D15F8C: u16 = 0x2ca;
    pub const SCEventEmptyPacket: u16 = 0x249;
    pub const SCListSkillActiveTypsPacket: u16 = 0x1fc;
    pub const SCSkillActiveTypeChangedPacket: u16 = 0x034;
    pub const SCGachaLootPackItemLogPacket: u16 = 0x16b;
    pub const SCGachaLootLogListPacket: u16 = 0x2c2;
    pub const SCInstantGameEnterMessagesPacket: u16 = 0x286;
    pub const SCInstantGameMemberValuesPacket: u16 = 0x0a8;
    pub const SCInstantTimePacket: u16 = 0x077;
    pub const SCDisarmamentChangedPacket: u16 = 0x26a;
    pub const SCHighAbilityActivedPacket: u16 = 0x21f;
    pub const SCHighAbilityExpChangedPacket: u16 = 0x270;
    pub const SCHighAbilityLevelUpPacket: u16 = 0x12d;
    pub const SCHighAbilityOrderChangedPacket: u16 = 0x2b9;
    pub const SCBlessUthstinInitStatsPacket: u16 = 0x277;
    pub const SCBlessUthstinExtendMaxStatsPacket: u16 = 0x2bc;
    pub const SCBlessUthstinConsumeApplyStatsPacket: u16 = 0x163;
    pub const SCBlessUthstinApplyStatsPacket: u16 = 0x072;
    pub const SCAboxBlessUthstinApplyStatsPacket: u16 = 0x25d;
    pub const SCDoodadOwnershipTimeResetPacket: u16 = 0x109;
    pub const SCHeirLevelUpPacket: u16 = 0x08d;
    pub const SCDepartureServerPassportPacket: u16 = 0x20e;
    pub const SCTowerDefActiveInfoListPacket: u16 = 0x127;
    pub const SCHeirSkillListPacket: u16 = 0x0a3;
    pub const SCActivatedHeirSkillPacket: u16 = 0x18a;
    pub const SCResetHeirSkillPacket: u16 = 0x22b;
    pub const SCCharacterPortalsPacket: u16 = 0x1c4;
    pub const SCCharacterReturnDistrictsPacket: u16 = 0x1bf;
    pub const SCCharacterLaborPowerChangedPacket: u16 = 0x1bb;
    pub const SCCharacterBoundPacket: u16 = 0x216;
    pub const SCKockBackUnitPacket: u16 = 0x0b7;
    pub const SCItemDetailUpdatedPacket: u16 = 0x191;
    pub const SCUnitEquipmentsChangedPacket: u16 = 0x2ba;
    pub const SCCofferContentsPacket: u16 = 0x122;
    pub const SCItemAcquisitionPacket: u16 = 0x2d2;
    pub const SCItemGradeEnchantResultPacket: u16 = 0x1cd;
    pub const SCLinkTextForEnchantBroadcastPacket: u16 = 0x1b5;
    pub const SCCvFCombatRelationshipPacket: u16 = 0x099;
    pub const SCAddHousePacket: u16 = 0x07f;
    pub const SCChatSpamConfigPacket: u16 = 0x2d6;
    pub const SCTeamMemberDisconnectedPacket: u16 = 0x1d7;
    pub const SCZoneGroupStateStartPacket: u16 = 0x20c;
    pub const SCZoneGroupStateEndPacket: u16 = 0x23b;
    pub const SCZoneGroupStateScorePacket: u16 = 0x1fe;
    pub const SCZoneGroupStateBriefingPacket: u16 = 0x28f;
    pub const SCZoneGroupStateWinnerPacket: u16 = 0x114;
    pub const SCOtherTradeItemPutupPacket: u16 = 0x069;
    pub const SCLootDiceNotifyPacket: u16 = 0x2cc;
    pub const SCAbilitySetAllInfoPacket: u16 = 0x043;
    pub const SCDoodadCreatedPacket: u16 = 0x26d;
    pub const SCDoodadsCreatedPacket: u16 = 0x210;
    pub const SCMailBodyPacket: u16 = 0x1ef;
    pub const SCMateEquipmentChangedPacket: u16 = 0x128;
    pub const SCSoldItemListPacket: u16 = 0x290;
    pub const SCAuctionPostedPacket: u16 = 0x0e1;
    pub const SCAuctionCanceledPacket: u16 = 0x0bb;
    pub const SCPlotEventPacket: u16 = 0x247;
    pub const SCActabilityPacket: u16 = 0x113;
    pub const SCGimmicksCreatedPacket: u16 = 0x0d9;
    pub const SCWorldAABBPacket: u16 = 0x24a;
    pub const SCGmDumpQuestsPacket: u16 = 0x0fc;
    pub const off_39D17410: u16 = 0x09d;
    pub const SCGmDumpActabilityPacket: u16 = 0x1a6;
    pub const SCPortalSavedPacket: u16 = 0x297;
    pub const SCOtherTradeItemTookdownPacket: u16 = 0x0db;
    pub const off_39D174AC: u16 = 0x0db;
    pub const SCLoadInstancePacket: u16 = 0x194;
    pub const SCZonePermissionChangedPacket: u16 = 0x25f;
    pub const SCResponseCommonFarmListPacket: u16 = 0x048;
    pub const SCTransferTelescopeUnitsPacket: u16 = 0x071;
    pub const SCBossTelescopeUnitsPacket: u16 = 0x181;
    pub const SCSchoolOfFishDoodadsPacket: u16 = 0x037;
    pub const SCExpeditionSummonSuggestPacket: u16 = 0x208;
    pub const off_39D1769C: u16 = 0x02b;
    pub const SCUnitAiAggroPacket: u16 = 0x0c7;
    pub const SCCharacterGenderAndModelModifiedPacket: u16 = 0x2b3;
    pub const SCAccountAttributeListPacket: u16 = 0x0ca;
    pub const SCAccountAttributeUpdatedPacket: u16 = 0x2be;
    pub const SCIndunPortalsPacket: u16 = 0x0bf;
    pub const SCIndunPortalSpawnPacket: u16 = 0x0c2;
    pub const SCItemLinkTextForLootPackItemBroadcastPacket: u16 = 0x267;
    pub const SCGachaLootPackItemResultPacket: u16 = 0x2a5;
    pub const off_39D1784C: u16 = 0x1b8;
    pub const SCHouseTradeListPacket: u16 = 0x2c8;
    pub const SCCreateCharacterResponsePacket: u16 = 0x236;
    pub const SCEditCharacterResponsePacket: u16 = 0x2d7;
    pub const CharacterListPacket: u16 = 0x076;
    pub const SCSlaveEquipmentChangedPacket: u16 = 0x203;
    pub const SCOneUnitMovementPacket: u16 = 0x084;
    pub const SCImpulseUnitPacket: u16 = 0x16e;
    pub const SCMyHousePacket: u16 = 0x2d1;
    pub const SCHouseTaxInfoPacket: u16 = 0x038;
    pub const SCConstructHouseTaxPacket: u16 = 0x166;
    pub const SCHouseSetForSalePacket: u16 = 0x211;
    pub const SCJoinedTeamPacket: u16 = 0x27b;
    pub const SCTeamLootingRuleChangedPacket: u16 = 0x29c;
    pub const SCSiegeDeclaredPacket: u16 = 0x1a4;
    pub const SCSiegeSubHqPacket: u16 = 0x0c5;
    pub const SCQuestsPacket: u16 = 0x1eb;
    pub const SCLootingBagPacket: u16 = 0x1dd;
    pub const SCGotMailPacket: u16 = 0x080;
    pub const SCChargeMoneyPaidPacket: u16 = 0x102;
    pub const SCAuctionSearchedPacket: u16 = 0x219;
    pub const SCAuctionLowestPricePacket: u16 = 0x0ef;
    pub const SCAuctionMessagePacket: u16 = 0x2b4;
    pub const SCGimmickMovementPacket: u16 = 0x1cb;
    pub const SCQuestContextStartedPacket: u16 = 0x16c;
    pub const SCQuestContextUpdatedPacket: u16 = 0x15c;
    pub const SCGmDumpNpcPacket: u16 = 0x2b6;
    pub const SCGmDumpMatePacket: u16 = 0x0dc;
    pub const SCGmDumpSlavePacket: u16 = 0x05d;
    pub const SCGmDumpMailPacket: u16 = 0x07b;
    pub const SCGmDumpCharCustomPacket: u16 = 0x1c0;
    pub const SCTradeMoneyPutupPacket: u16 = 0x039;
    pub const SCOtherTradeMoneyPutupPacket: u16 = 0x0a6;
    pub const SCTradeMadePacket: u16 = 0x167;
    pub const SCShipyardStatePacket: u16 = 0x065;
    pub const SCCharDetailPacket: u16 = 0x054;
    pub const SCLoginCharInfoHousePacket: u16 = 0x2d0;
    pub const SCTelescopeUnitsPacket: u16 = 0x2ce;
    pub const off_39D1B44C: u16 = 0x035;
    pub const SCUnitMovementsPacket: u16 = 0x027;
    pub const SCItemTaskSuccessPacket: u16 = 0x024;
    pub const SCUnitBountyMoneyPacket: u16 = 0x218;
    pub const SCFvFCombatRelationshipPacket: u16 = 0x016;
    pub const SCHouseStatePacket: u16 = 0x287;
    pub const SCGmDumpDoodadPacket: u16 = 0x1b4;
    pub const SCSetBountyPermittedPacket: u16 = 0x1f4;
    pub const SCSetBountyDonePacket: u16 = 0x1d1;
    pub const SCBountyPaidPacket: u16 = 0x0c8;
    pub const SCUnitStatePacket: u16 = 0x204;
    pub const SCSiegeStatePacket: u16 = 0x164;
    pub const SCDominionDataPacket: u16 = 0x1f8;
    pub const SCGamePointChangedPacket: u16 = 0x24f;
    pub const SCNationListPacket: u16 = 0x0aa;
    pub const SCFactionRelationListPacket: u16 = 0x148;
    pub const SCFamilyDescPacket: u16 = 0x0df;
    pub const SCFamilyMemberAddedPacket: u16 = 0x2d8;
    pub const SCBattleFieldRecordUpdatedPacket: u16 = 0x207;
    pub const SCFamilyCreatedPacket: u16 = 0x13f;
    pub const CharacterStatePacket: u16 = 0x17e;
    pub const SCFactionCreatedPacket: u16 = 0xfff;
    pub const SCFactionSetRelationStatePacket: u16 = 0xfff;
    pub const SCDominionTaxRatePacket: u16 = 0x1e9;
    pub const SCNationalTaxRatePacket: u16 = 0x220;
    pub const SCCharBriefPacket: u16 = 0x168;
    pub const SCPlayTimeNoticePacket: u16 = 0x1d4;
    pub const SCPortalInfoSavedPacket: u16 = 0x297;
    pub const SCItemSocketingLunagemResultPacket: u16 = 0x09e;
    pub const SCItemSocketingLunastoneResultPacket: u16 = 0x121;
    pub const SCGradeEnchantBroadcastPacket: u16 = 0x1b5;
    pub const SCHouseBuildPayChangedPacket: u16 = 0xfff;
    pub const SCTeamBecameRaidTeamPacket: u16 = 0x2d9;
    pub const SCAttachmentTakenPacket: u16 = 0x015;
    pub const SCBondDoodadPacket: u16 = 0x088;
    pub const SCUnbondDoodadPacket: u16 = 0x27a;
    pub const SCTradeOkUpdatePacket: u16 = 0x13d;
    pub const SCChangeJuryOKCountPacket: u16 = 0x153;
    pub const SCChangeJuryVerdictCountPacket: u16 = 0x231;
    pub const SCTrialAudienceJoinedPacket: u16 = 0x1cc;
    pub const SCTrialAudienceLeftPacket: u16 = 0x137;
    pub const SCSkillUpgradedPacket: u16 = 0xfff;
    pub const SCExpeditionRoleChangedPacket: u16 = 0x177;
    pub const SCItemUccDataChangedPacket: u16 = 0x12c;
    pub const SCCofferContentsUpdatePacket: u16 = 0x122;
    pub const SCResultRestrictCheckPacket: u16 = 0x15d;
    pub const SCTeamMemberRoleChangedPacket: u16 = 0x173;
    pub const SCHousingRecoverTogglePacket: u16 = 0x090;
    pub const SCKnockBackUnitPacket: u16 = 0x0b7;
    pub const SCLootDicePacket: u16 = 0x28e;
    pub const SCAggroTargetChanged: u16 = 0x1d9;
    pub const SCShowCommonFarmPacket: u16 = 0x241;
    pub const SCSlaveStatePacket: u16 = 0x188;
    pub const SCSuspectGoingBotTrial: u16 = 0x00e;
    pub const SCToggleBeautyshopResponsePacket: u16 = 0x02d;
    pub const SCUnitOfflinePacket: u16 = 0x07e;
    pub const SCUnknownPacket: u16 = 0xfff;
    pub const SCUserNoteLoadedPacket: u16 = 0x28b;
    pub const SCAiAggroPacket: u16 = 0x0c7;
    pub const SCCancelCharacterDeleteResponsePacket: u16 = 0x183;
    pub const SCCrimeChangedPacket: u16 = 0x002;
    pub const SCDeleteCharacterResponsePacket: u16 = 0x2a2;
    pub const SCDoodadQuestAcceptPacket: u16 = 0x268;
    pub const SCGradeEnchantResultPacket: u16 = 0x1cd;
    pub const SCInstantGameAddPointPacket: u16 = 0xfff;
    pub const SCInstantGameUnkPacket: u16 = 0xfff;
    pub const SCInvenExpandedPacket: u16 = 0x051;
    pub const SCLootBagDataPacket: u16 = 0x1dd;
    pub const SCLpManagedPacket: u16 = 0x1e8;
    pub const SCMateStatePacket: u16 = 0x10b;
    pub const SCMyHouseRemovedPacket: u16 = 0xfff;
    pub const CSQuestAcceptConditionalPacket: u16 = 0x139;
    pub const SCAreaTeamMessagePacket: u16 = 0x132;
    pub const SCCharacterListPacket: u16 = 0x076;
    pub const SCCharacterStatePacket: u16 = 0x17e;
    pub const SCChatLocalizedMessagePacket: u16 = 0xfff;
    pub const SCCraftItemUnlockPacket: u16 = 0x242;
    pub const SCFactionListPacket: u16 = 0x296;
    pub const SCInstantGameInviteTimeoutPacket: u16 = 0xfff;
    pub const SCInstantGameStatePacket: u16 = 0xfff;
    pub const SCInvitationCanceledPacket: u16 = 0x2af;
    pub const SCItemTaskNotifyPacket: u16 = 0xfff;
    pub const SCNationShowRenameUIPacket: u16 = 0x28c;
    pub const SCNpcInteractionStatusChangedPacket: u16 = 0x049;
    pub const SCRankCharacterPacket: u16 = 0xfff;
    pub const SCRankSnapshotPacket: u16 = 0xfff;
    pub const SCTeleportUnitPacket: u16 = 0x157;
    pub const SCUnitImpulsePacket: u16 = 0x16e;
    pub const SCUnkPacket15: u16 = 0xfff;
    pub const SCUnkPacket16: u16 = 0xfff;
    pub const SCNotifyUIMessagePacket: u16 = 0x15d;
    pub const SCUiMessageNoticePacket: u16 = 0x214;
    pub const SCMoneyAmountPacket: u16 = 0x03f;
    pub const SCQuestAcceptConditionalPacket: u16 = 0x139;
    pub const SCQuestUnitReqFailedPacket: u16 = 0x1d0;
    pub const SCRacingResultPacket: u16 = 0x233;
    pub const SCSpecialtyGoodsListPacket: u16 = 0x006;
    pub const SCRepreSentCharacterPacket: u16 = 0x259;
    pub const SCWorldInteractionCanceledPacket: u16 = 0x08e;
    pub const SCSiegeZoneConfigPacket: u16 = 0x229;

    /// `(opcode, name)` pairs, for logging unknown / not-yet-ported packets.
    pub const NAMES: &[(u16, &str)] = &[
        (0x000, "X2EnterWorldResponsePacket"),
        (0x001, "SCTeamMemberJoinedPacket"),
        (0x002, "SCCrimeReportedPacket"),
        (0x003, "off_39D159A4"),
        (0x004, "SCCrimeDataPacket"),
        (0x005, "off_39D1592C"),
        (0x006, "SCSpecialtyGoodsListPacket"),
        (0x007, "SCInstanceVisitCountsPacket"),
        (0x008, "SCTimeOfDayPacket"),
        (0x009, "SCUccCheckecPacket"),
        (0x00a, "SCFactionImmigrateInviteResultPacket"),
        (0x00b, "SCInviteToInstantGamePacket"),
        (0x00c, "SCMailStatusUpdatedPacket"),
        (0x00d, "SCTodayAssignmentItemSentPacket"),
        (0x00e, "SCSuspectGoingBotTrialPacket"),
        (0x00f, "SCGmDumpGamePointPacket"),
        (0x010, "SCAchievementResetedPacket"),
        (0x011, "SCHeroVotingPacket"),
        (0x012, "SCQuestMailSentPacket"),
        (0x013, "SCTeamMemberLeavedPacket"),
        (0x014, "SCHeroRankingListPacket"),
        (0x015, "SCMailAttachmentTakenPacket"),
        (0x016, "SCFvFCombatRelationshipPacket"),
        (0x017, "SCUnitFlyingStateChangedPacket"),
        (0x018, "SCChangeTrialStatePacket"),
        (0x019, "SCMouldAskedPacket"),
        (0x01a, "SCDelayedTaskOnInGameNotifyPacket"),
        (0x01b, "SCQuestRewardedByMailPacket"),
        (0x01c, "SCDiceBidRuleChangedPacket"),
        (0x01d, "SCCannotStartTradePacket"),
        (0x01e, "SCShowQuestAreaPacket"),
        (0x01f, "SCCompletedQuestsPacket"),
        (0x020, "SCSendUserMusicPacket"),
        (0x021, "SCSlaveBoundPacket"),
        (0x022, "SCNationMemberStateChangePacket"),
        (0x023, "SCSysIndunIndexPacket"),
        (0x024, "SCItemTaskSuccessPacket"),
        (0x025, "SCSummonDefendantPacket"),
        (0x026, "SCSiegeReinforcePacket"),
        (0x027, "SCUnitMovementsPacket"),
        (0x028, "SCJuryBeSeatedPacket"),
        (0x029, "SCHeroInfoUpdatedPacket"),
        (0x02a, "SCExpdWarHistoriesPacket"),
        (0x02b, "off_39D1769C"),
        (0x02c, "SCGmDumpGuidActionSlotPacket"),
        (0x02d, "SCToggleBeautyshopResponsePacket"),
        (0x02e, "SCJuryWaitingNumberPacket"),
        (0x02f, "SCReqBattleFieldPacket"),
        (0x030, "SCTradeStartedPacket"),
        (0x031, "SCDeleteBlockedUserPacket"),
        (0x032, "SCSnowingEverywherePacket"),
        (0x033, "SCHeroElectionMailPacket"),
        (0x034, "SCSkillActiveTypeChangedPacket"),
        (0x035, "off_39D1B44C"),
        (0x036, "SCStoreTradeFailedPacket"),
        (0x037, "SCSchoolOfFishDoodadsPacket"),
        (0x038, "SCHouseTaxInfoPacket"),
        (0x039, "SCTradeMoneyPutupPacket"),
        (0x03a, "SCHouseFarmPacket"),
        (0x03b, "SCExpeditionWarHistoriesPacket"),
        (0x03c, "SCDoodadChangedPacket"),
        (0x03d, "SCInitialConfigPacket"),
        (0x03e, "SCUpdatedSlaveSourceItemPacket"),
        (0x03f, "SCMoneyAmountPacket"),
        (0x040, "SCFestivalZoneStatePacket"),
        (0x041, "SCDeleteFriendPacket"),
        (0x042, "SCCombatTextPacket"),
        (0x043, "SCAbilitySetAllInfoPacket"),
        (0x044, "SCExpeditionShowRenameUIPacket"),
        (0x045, "SCTenProtectStubCallPacket2"),
        (0x046, "SCExpeditionApplicantResultPacket"),
        (0x047, "SCTeamAskAcceptOwnerOfferPacket"),
        (0x048, "SCResponseCommonFarmListPacket"),
        (0x049, "SCNpcInteractionStatusChangePacket"),
        (0x04a, "SCTeamAckRiskyActionPacket"),
        (0x04b, "SCExpeditionWarDeclarationMoneyPacket"),
        (0x04c, "SCTowerDefStartPacket"),
        (0x04d, "SCFactionMobilizationOrderSuccessPacket"),
        (0x04e, "SCBuffStatePacket"),
        (0x04f, "SCBotSuspectArrestedPacket"),
        (0x050, "SCUnitInvisiblePacket"),
        (0x051, "SCInvenExpandedPacket"),
        (0x052, "SCFamilyInvitationPacket"),
        (0x053, "SCUnitDeathPacket"),
        (0x054, "SCCharDetailPacket"),
        (0x055, "SCBmPointPacket"),
        (0x056, "SCFamilyInfoSetPacket"),
        (0x057, "SCAskToJoinTeamPacket"),
        (0x058, "SCInstantGameShipStatusPacket"),
        (0x059, "SCNpcInteractionEndedByZonePacket"),
        (0x05a, "SCTenProtectStubCallPacket5"),
        (0x05b, "SCIsUnitInFarmPacket"),
        (0x05c, "SCRaceCongestionPacket"),
        (0x05d, "SCGmDumpSlavePacket"),
        (0x05e, "SCGameGuardRequestPacket"),
        (0x05f, "SCTradeItemPutupPacket"),
        (0x060, "SCMailListEndPacket"),
        (0x061, "SCDoodadPhaseChangedPacket"),
        (0x062, "SCAccountWarnedCodePacket"),
        (0x063, "SCCharacterInvenInitPacket"),
        (0x064, "SCUnderWaterPacket"),
        (0x065, "SCShipyardStatePacket"),
        (0x066, "SCMailSentPacket"),
        (0x067, "SCBountyListPacket"),
        (0x068, "SCSetExpeditionProtectDatePacket"),
        (0x069, "SCOtherTradeItemPutupPacket"),
        (0x06a, "SCExpertExpandedPacket"),
        (0x06b, "SCUnitNameChangedPacket"),
        (0x06c, "SCTowerDefListPacket"),
        (0x06d, "SCTrialCancledPacket"),
        (0x06e, "SCSpecialtyRatioPacket"),
        (0x06f, "off_39D151DC"),
        (0x070, "SCAccountAttributeConfigPacket"),
        (0x071, "SCTransferTelescopeUnitsPacket"),
        (0x072, "SCBlessUthstinApplyStatsPacket"),
        (0x073, "SCDoodadPhaseMsgPacket"),
        (0x074, "SCPremiumServiceBuyCountPacket"),
        (0x075, "SCAuctionSoldRecordSearchedPacket"),
        (0x076, "CharacterListPacket"),
        (0x077, "SCInstantTimePacket"),
        (0x078, "SCHeroListPacket"),
        (0x079, "SCDominionTaxChangedPacket"),
        (0x07a, "SCCharacterResurrectedPacket"),
        (0x07b, "SCGmDumpMailPacket"),
        (0x07c, "SCChatMessagePacket"),
        (0x07d, "SCTowerDefWaveStartPacket"),
        (0x07e, "SCSetUnitOfflinePacket"),
        (0x07f, "SCAddHousePacket"),
        (0x080, "SCGotMailPacket"),
        (0x081, "SCResetDemoCharItemsPacket"),
        (0x082, "SCEmblemUploadedPacket"),
        (0x083, "SCSlaveCreatedPacket"),
        (0x084, "SCOneUnitMovementPacket"),
        (0x085, "SCNewDayStartPacket"),
        (0x086, "SCUnitLocationPacket"),
        (0x087, "SCTransferTelescopeToggledPacket"),
        (0x088, "SCAttachToDoodadPacket"),
        (0x089, "SCBossTelescopeToggledPacket"),
        (0x08a, "SCTrionConfigPacket"),
        (0x08b, "SCSecondPassSettedPacket"),
        (0x08c, "SCAchievementsPacket"),
        (0x08d, "SCHeirLevelUpPacket"),
        (0x08e, "SCCancelWorldInteractionPacket"),
        (0x08f, "SCScaleEnchantBroadcastPacket"),
        (0x090, "SCToggleHousingRecoverPacket"),
        (0x091, "SCFamilyExpChangeNotifyPacket"),
        (0x092, "SCPrepareLeaveWorldPacket"),
        (0x093, "SCICSBuyResultPacket"),
        (0x094, "SCInstantGameStartPacket"),
        (0x095, "SCEmotionExpressedPacket"),
        (0x096, "SCChatTokenPacket"),
        (0x097, "SCPlaySequencePacket"),
        (0x098, "SCReportedSpammerPacket"),
        (0x099, "SCCvFCombatRelationshipPacket"),
        (0x09a, "SCAboxTeleportPacket"),
        (0x09b, "SCDominionNonPvpStartedPacket"),
        (0x09c, "SCFamilyChangeMemberRolePacket"),
        (0x09d, "off_39D17410"),
        (0x09e, "SCSocketingResultPacket"),
        (0x09f, "SCAccountAttendanceRewardedPacket"),
        (0x0a0, "SCAppellationChangedPacket"),
        (0x0a1, "SCSecondPassCheckOverFailedPacket"),
        (0x0a2, "SCPlotChannelingStoppedPacket"),
        (0x0a3, "SCHeirSkillListPacket"),
        (0x0a4, "SCHousingDecoLimitExpandedPacket"),
        (0x0a5, "SCDoodadUccStringPacket"),
        (0x0a6, "SCTradeItemTookdownPacket"),
        (0x0a7, "SCHeroMobilizationOrderUpdatedPacket"),
        (0x0a8, "SCInstantGameMemberValuesPacket"),
        (0x0a9, "SCCrimeRecordsPacket"),
        (0x0aa, "SCNationListPacket"),
        (0x0ab, "SCExpeditionApplicantAddPacket"),
        (0x0ac, "SCInstantGameRoundResultPacket"),
        (0x0ad, "SCAbilityExpChangedPacket"),
        (0x0ae, "SCGmDumpDailyResetPacket"),
        (0x0af, "SCAbilitySwappedPacket"),
        (0x0b0, "SCCancelInstantGamePacket"),
        (0x0b1, "SCUnitModelPostureChangedPacket"),
        (0x0b2, "SCEnsembleSuggestedPacket"),
        (0x0b3, "SCTutorialSavedPacket"),
        (0x0b4, "SCSecondPassAccountLockedPacket"),
        (0x0b5, "SCPortalDeletedPacket"),
        (0x0b6, "SCAchievementCompletedPacket"),
        (0x0b7, "SCKockBackUnitPacket"),
        (0x0b8, "SCTaxItemConfigPacket"),
        (0x0b9, "SCExpeditionApplicantsGetPacket"),
        (0x0ba, "SCExpeditionSummonGetPacket"),
        (0x0bb, "SCAuctionCanceledPacket"),
        (0x0bc, "SCMateEquipmentFlagsChangedPacket"),
        (0x0bd, "SCDuelChallengedPacket"),
        (0x0be, "SCExpeditionRejoinFailPacket"),
        (0x0bf, "SCIndunPortalsPacket"),
        (0x0c0, "SCTeamRemoteMembersExPacket"),
        (0x0c1, "SCSoundAreaEventPacket"),
        (0x0c2, "SCIndunPortalSpawnPacket"),
        (0x0c3, "SCFamilyTitleChangedPacket"),
        (0x0c4, "SCSpamMailReportedPacket"),
        (0x0c5, "SCSiegeSubHqPacket"),
        (0x0c6, "SCUnlockCurrencySlotPacket"),
        (0x0c7, "SCUnitAiAggroPacket"),
        (0x0c8, "SCBountyPaidPacket"),
        (0x0c9, "SCResidentInfoListPacket"),
        (0x0ca, "SCAccountAttributeListPacket"),
        (0x0cb, "SCTelescopeToggledPacket"),
        (0x0cc, "SCSpamReportedPacket"),
        (0x0cd, "SCCombatFirstHitPacket"),
        (0x0ce, "SCExpeditionWarKillScorePacket"),
        (0x0cf, "SCMateSpawnedPacket"),
        (0x0d0, "SCRebuildHouseTaxInfo"),
        (0x0d1, "SCExpChangedPacket"),
        (0x0d2, "SCMineAmountPacket"),
        (0x0d3, "off_39D15B84"),
        (0x0d4, "SCMailReturnedPacket"),
        (0x0d5, "SCExpeditionApplicantRejectPacket"),
        (0x0d6, "SCFamilyChangeMemberLevelPacket"),
        (0x0d7, "SCMailRemovedPacket"),
        (0x0d8, "SCActionSlotsPacket"),
        (0x0d9, "SCGimmicksCreatedPacket"),
        (0x0da, "SCQuestNotifierInitPacket"),
        (0x0db, "SCOtherTradeItemTookdownPacket"),
        (0x0dc, "SCGmDumpMatePacket"),
        (0x0dd, "SCNationRelationVotePacket"),
        (0x0de, "SCSkillCooldownResetPacket"),
        (0x0df, "SCFamilyDescPacket"),
        (0x0e0, "SCICSCheckTimePacket"),
        (0x0e1, "SCAuctionPostedPacket"),
        (0x0e2, "SCNotifyExpeditionWarResultPacket"),
        (0x0e3, "SCKickedPacket"),
        (0x0e4, "SCRulingClosedPacket"),
        (0x0e5, "SCMailFailedPacket"),
        (0x0e6, "SCForceAttackSetPacket"),
        (0x0e7, "SCNationMemberRemovePacket"),
        (0x0e8, "SCFriendsPacket"),
        (0x0e9, "SCUnitDamagedPacket"),
        (0x0ea, "SCRestrictInfoPacket"),
        (0x0eb, "SCDoodadsRemovedPacket"),
        (0x0ec, "SCUnitCollisionResultDebugPacket"),
        (0x0ed, "SCRacingStatePacket"),
        (0x0ee, "SCFamilyMemberNameChangedPacket"),
        (0x0ef, "SCAuctionLowestPricePacket"),
        (0x0f0, "SCQuestContextFailedPacket"),
        (0x0f1, "SCRejectedTeamPacket"),
        (0x0f2, "SCSecondPassKeyTablesPacket"),
        (0x0f3, "SCSkillsResetPacket"),
        (0x0f4, "SCTeamMemberMovedPacket"),
        (0x0f5, "SCGmDumpItemGradeEnchantRatioPacket"),
        (0x0f6, "SCRankAlarmPacket"),
        (0x0f7, "SCHouseResetForSalePacket"),
        (0x0f8, "SCPauseUserMusicPacket"),
        (0x0f9, "SCDailyResetPacket"),
        (0x0fa, "SCTradeCanceledPacket"),
        (0x0fb, "SCEnvDamagePacket"),
        (0x0fc, "SCGmDumpQuestsPacket"),
        (0x0fd, "SCEmblemDownloadedPacket"),
        (0x0fe, "SCErrorMsgPacket"),
        (0x0ff, "SCICSGoodsDetail"),
        (0x100, "SCDuelStartedPacket"),
        (0x101, "SCExpeditionSponsorChangedPacket"),
        (0x102, "SCChargeMoneyPaidPacket"),
        (0x103, "SCLeavedTeamPacket"),
        (0x104, "off_39D15B9C"),
        (0x105, "SCScheduleItemSentPacket"),
        (0x106, "SCAbilitySetUpdatedPacket"),
        (0x107, "SCNationalMonumentChangedPacket"),
        (0x108, "SCSpawnedMonitorNpcsPacket"),
        (0x109, "SCDoodadOwnershipTimeResetPacket"),
        (0x10a, "SCFamilyMemberOnlinePacket"),
        (0x10b, "SCMateStatusPacket"),
        (0x10c, "SCAccountAttributeRemovedPacket"),
        (0x10d, "SCTencentHealthCareMsgPacket"),
        (0x10e, "SCUnitTrackedPacket"),
        (0x10f, "SCNpcInteractionSkillListPacket"),
        (0x110, "SCMonitorNpcSpawnedPacket"),
        (0x111, "SCScheduledEventEndedPacket"),
        (0x112, "SCCriminalArrestedPacket"),
        (0x113, "SCActabilityPacket"),
        (0x114, "SCZoneGroupStateWinnerPacket"),
        (0x115, "SCTeamHandOverOwnerOfferResultPacket"),
        (0x116, "SCDeclarationFailureReasonPacket"),
        (0x117, "SCUnitGmModeChangedPacket"),
        (0x118, "SCNuonsArrowMsgPacket"),
        (0x119, "SCFactionKickToOriginResultPacket"),
        (0x11a, "SCLootableStatePacket"),
        (0x11b, "SCSkillFiredPacket"),
        (0x11c, "SCDoodadCompleteQuestPacket"),
        (0x11d, "SCSecondPassReservedClearTimePacket"),
        (0x11e, "SCAddFriendPacket"),
        (0x11f, "SCInstantGameKillstreakResetPacket"),
        (0x120, "SCExpeditionRecruitmentsGetPacket"),
        (0x121, "SCEnchantMagicalResultPacket"),
        (0x122, "SCCofferContentsPacket"),
        (0x123, "SCExpeditionRolePolicyChangedPacket"),
        (0x124, "SCEscapeSlavePacket"),
        (0x125, "SCExpeditionImmigrationListPacket"),
        (0x126, "SCSummonJuryPacket"),
        (0x127, "SCTowerDefActiveInfoListPacket"),
        (0x128, "SCMateEquipmentChangedPacket"),
        (0x129, "SCFamilyNameChangeNotifyPacket"),
        (0x12a, "SCUnitPortalUsedPacket"),
        (0x12b, "SCBuffUpdatedPacket"),
        (0x12c, "SCItemUccChangedPacket"),
        (0x12d, "SCHighAbilityLevelUpPacket"),
        (0x12e, "SCUnitPointsPacket"),
        (0x12f, "SCDominionOwnerChangedPacket"),
        (0x130, "SCMailForceOpenPacket"),
        (0x131, "SCItemSmeltingResultPacket"),
        (0x132, "SCAreaTeamMsgPacket"),
        (0x133, "SCPlotCastingStoppedPacket"),
        (0x134, "off_39D15A64"),
        (0x135, "SCTrialWaitStatusPacket"),
        (0x136, "SCScheduleItemUpdatePacket"),
        (0x137, "SCAudienceLeftPacket"),
        (0x138, "SCNotifyResurrectionPacket"),
        (0x139, "SCQuestContextAcceptConditionalPacket"),
        (0x13a, "SCReconnectAuthPacket"),
        (0x13b, "SCAbilitySetSlotCountUpdatedPacket"),
        (0x13c, "SCExpertLimitModifiedPacket"),
        (0x13d, "SCOtherTradeOkPacket"),
        (0x13e, "SCRecoverableExpPacket"),
        (0x13f, "SCFamilyCreatedPacket"),
        (0x140, "SCSensitiveOperationVerifySuccessPacket"),
        (0x141, "SCExpeditionMemberListPacket"),
        (0x142, "SCAntibotPunishPacket"),
        (0x143, "SCFactionFriendshipChangedPacket"),
        (0x144, "SCUnitOpenEquipInfoPacket"),
        (0x145, "SCAppellationGainedPacket"),
        (0x146, "SCExpeditionExpAddReceivedPacket"),
        (0x147, "SCGmDumpRestrictInfoPacket"),
        (0x148, "SCFactionRelationListPacket"),
        (0x149, "SCGmDumpInventoryPacket"),
        (0x14a, "SCExpeditionImmgrationCancelPacket"),
        (0x14b, "SCUnhungPacket"),
        (0x14c, "SCQuestContextCompletedPacket"),
        (0x14d, "SCConflictZoneHonorPointSumPacket"),
        (0x14e, "SCTenProtectStubCallPacket3"),
        (0x14f, "SCInGameShopConfigPacket"),
        (0x150, "SCFactionDeclareHostileResultPacket"),
        (0x151, "SCInstantGameEndPacket"),
        (0x152, "SCRefreshTeamMemberPacket"),
        (0x153, "SCChangeJuryOkCountPacket"),
        (0x154, "SCGmDumpEquipmentPacket"),
        (0x155, "SCBlinkUnitPacket"),
        (0x156, "SCHousePermissionChangedPacket"),
        (0x157, "SCUnitTeleportPacket"),
        (0x158, "SCResponseCombatUnitsPacket"),
        (0x159, "SCIdleKickPacket"),
        (0x15a, "SCFollowRespPacket"),
        (0x15b, "SCHouseRotatedPacket"),
        (0x15c, "SCQuestContextUpdatedPacket"),
        (0x15d, "SCResultRestrictCheckPacket"),
        (0x15e, "SCExpeditionDismissedPacket"),
        (0x15f, "SCExpeditionOwnerChangedPacket"),
        (0x160, "SCHouseRemovedPacket"),
        (0x161, "SCPremiumBonusListPacket"),
        (0x162, "SCProcessingInstancePacket"),
        (0x163, "SCBlessUthstinConsumeApplyStatsPacket"),
        (0x164, "SCSiegeStatePacket"),
        (0x165, "SCCanStartTradePacket"),
        (0x166, "SCConstructHouseTaxPacket"),
        (0x167, "SCTradeMadePacket"),
        (0x168, "SCCharBriefPacket"),
        (0x169, "SCPlotProcessingTimePacket"),
        (0x16a, "SCGmDumpGuidPacket"),
        (0x16b, "SCGachaLootPackItemLogPacket"),
        (0x16c, "SCQuestContextStartedPacket"),
        (0x16d, "SCResetDemoCharPacket"),
        (0x16e, "SCImpulseUnitPacket"),
        (0x16f, "SCTowerDefEndPacket"),
        (0x170, "SCSysIndunStatPacket"),
        (0x171, "SCInstantGameUnearnedWinPacket"),
        (0x172, "SCDoodadSoundPacket"),
        (0x173, "SCTeamMemberRoleChangePacket"),
        (0x174, "SCWorldAimPointPacket"),
        (0x175, "SCBuffRemovedPacket"),
        (0x176, "SCTeamAreaInvitedPacket"),
        (0x177, "SCExpeditionMemberRoleChangedPacket"),
        (0x178, "SCDoodadRemovedPacket"),
        (0x179, "SCSpecialAbilityLearnedPacket"),
        (0x17a, "SCPremiumPointChangedPacket"),
        (0x17b, "SCUnitIdleStatusPacket"),
        (0x17c, "SCBotSuspectReportedPacket"),
        (0x17d, "SCProtectSensitiveOperationResultPacket"),
        (0x17e, "CharacterStatePacket"),
        (0x17f, "SCGlideBuffRemovedPacket"),
        (0x180, "SCCombatClearedPacket"),
        (0x181, "SCBossTelescopeUnitsPacket"),
        (0x182, "SCMouldTakenPacket"),
        (0x183, "SCCancelCharacterDeleteResponsePacket"),
        (0x184, "SCDuelStartCountdownPacket"),
        (0x185, "SCAppliedToInstantGamePacket"),
        (0x186, "SCExpeditionApplicantDelPacket"),
        (0x187, "SCNpcFriendshipListPacket"),
        (0x188, "SCSlaveStatusPacket"),
        (0x189, "SCFriendStatusChangedPacket"),
        (0x18a, "SCActivatedHeirSkillPacket"),
        (0x18b, "SCReputationRelationChangedPacket"),
        (0x18c, "SCDoodadUccDataPacket"),
        (0x18d, "SCAskToJoinTeamAreaPacket"),
        (0x18e, "SCUccCharacterNameLoadedPacket"),
        (0x18f, "SCGmDumpAppellationPacket"),
        (0x190, "SCInstantGameScorePacket"),
        (0x191, "SCItemDetailUpdatedPacket"),
        (0x193, "SCDuelStatePacket"),
        (0x194, "SCLoadInstancePacket"),
        (0x195, "SCExpeditionRecruitmentAddPacket"),
        (0x196, "SCInstantGameUpdateTimePacket"),
        (0x197, "SCNationRelationSetGmPacket"),
        (0x198, "SCSplitCofferItemResultPacket"),
        (0x199, "SCExpeditionImmgrationPacket"),
        (0x19a, "SCShowDemoModeUiPacket"),
        (0x19b, "SCBuffLearnedPacket"),
        (0x19c, "SCLeavedChatChannelPacket"),
        (0x19d, "SCUnitPvPPointsChangedPacket"),
        (0x19e, "SCChatBubblePacket"),
        (0x19f, "SCNpcFriendshipChangedPacket"),
        (0x1a0, "SCHackGuardRetAddrsRequestPacket"),
        (0x1a1, "SCNationInfoSetPacket"),
        (0x1a2, "SCHungPacket"),
        (0x1a3, "SCNoticeMessagePacket"),
        (0x1a4, "SCSiegeDeclaredPacket"),
        (0x1a5, "SCTodayAssignmentChangedPacket"),
        (0x1a6, "SCGmDumpActabilityPacket"),
        (0x1a7, "SCPlaySoundPacket"),
        (0x1a8, "SCWorldInteractionSkillListPacket"),
        (0x1a9, "SCCharacterRenamedPacket"),
        (0x1aa, "SCExpeditionRolePolicyListPacket"),
        (0x1ab, "SCExpeditionCreatedPacket"),
        (0x1ac, "SCMouldListPacket"),
        (0x1ad, "SCUnitFactionChangedPacket"),
        (0x1ae, "SCSecondPassCreatedPacket"),
        (0x1af, "SCTrialBotReportedPacket"),
        (0x1b0, "SCUpdateBotCheckInfoPacket"),
        (0x1b1, "SCGmDumpSkillsPacket"),
        (0x1b2, "SCEventInfoCountPacket"),
        (0x1b3, "SCWorldRestrictOwnerChangePacket"),
        (0x1b4, "SCGmDumpDoodadPacket"),
        (0x1b5, "SCLinkTextForEnchantBroadcastPacket"),
        (0x1b6, "SCSlaveDespawnPacket"),
        (0x1b7, "SCQuestContextResetPacket"),
        (0x1b8, "off_39D1784C"),
        (0x1b9, "SCUnitLootingStatePacket"),
        (0x1ba, "SCCharacterGamePointsPacket"),
        (0x1bb, "SCCharacterLaborPowerChangedPacket"),
        (0x1bc, "SCSkillEndedPacket"),
        (0x1bd, "SCNaviTeleportPacket"),
        (0x1be, "SCSensitiveOperationVerifyUrlPacket"),
        (0x1bf, "SCCharacterReturnDistrictsPacket"),
        (0x1c0, "SCGmDumpCharCustomPacket"),
        (0x1c1, "SCExpeditionSummonPacket"),
        (0x1c2, "SCOverHeadMarkerSetPacket"),
        (0x1c3, "SCZoneFogMasksPacket"),
        (0x1c4, "SCCharacterPortalsPacket"),
        (0x1c5, "SCUnitEquipmentIdsPacket"),
        (0x1c6, "SCResidentMapPacket"),
        (0x1c7, "SCCharacterInvenContentsPacket"),
        (0x1c8, "SCHeroSeasonOffPacket"),
        (0x1c9, "SCFactionImmigrateInvitePacket"),
        (0x1ca, "SCNationMemberAddPacket"),
        (0x1cb, "SCGimmickMovementPacket"),
        (0x1cc, "SCAudienceJoinedPacket"),
        (0x1cd, "SCItemGradeEnchantResultPacket"),
        (0x1ce, "SCMileageChangedPacket"),
        (0x1cf, "SCActiveWeaponChangedPacket"),
        (0x1d0, "off_39D15098"),
        (0x1d1, "SCSetBountyDonePacket"),
        (0x1d2, "SCGmDumpReturnDistrictPacket"),
        (0x1d3, "SCWorldQueuePacket"),
        (0x1d4, "SCPlayTimeNoticePacket"),
        (0x1d5, "SCTodayAssignmentGoalPacket"),
        (0x1d6, "SCSecondPassCheckedPacket"),
        (0x1d7, "SCTeamMemberDisconnectedPacket"),
        (0x1d8, "SCExpeditionApplicantAcceptPacket"),
        (0x1d9, "SCAggroTargetChangedPacket"),
        (0x1da, "SCExpeditionWarStatePacket"),
        (0x1db, "SCSkillStartedPacket"),
        (0x1dc, "SCAuctionMoneyPacket"),
        (0x1dd, "SCLootingBagPacket"),
        (0x1de, "SCUnitVisualOptionsPacket"),
        (0x1df, "SCCooldownsPacket"),
        (0x1e0, "off_39D15B90"),
        (0x1e1, "SCHouseOwnerNameChangedPacket"),
        (0x1e2, "SCGmDumpCompletedQuestsPacket"),
        (0x1e3, "SCAreaChatBubblePacket"),
        (0x1e4, "SCHouseSoldPacket"),
        (0x1e5, "SCFamilyOwnerChangedPacket"),
        (0x1e6, "SCReputationChangedPacket"),
        (0x1e7, "SCFamilyRemovedPacket"),
        (0x1e8, "SCLpManagedPacket"),
        (0x1e9, "SCDominionTaxratePacket"),
        (0x1ea, "SCMailDeletedPacket"),
        (0x1eb, "SCQuestsPacket"),
        (0x1ec, "SCGmDumpAchievementPacket"),
        (0x1ed, "SCFogExploredBitsPacket"),
        (0x1ee, "SCBuffCreatedPacket"),
        (0x1ef, "SCMailBodyPacket"),
        (0x1f0, "SCRevenueSanctionPacket"),
        (0x1f1, "SCRefurbishmentResultPacket"),
        (0x1f2, "SCDoodadInteractionCallbackPacket"),
        (0x1f3, "SCInstantGameReadyPacket"),
        (0x1f4, "SCSetBountyPermittedPacket"),
        (0x1f5, "SCFactionMobilizationOrderPacket"),
        (0x1f6, "SCCastingDelayedPacket"),
        (0x1f7, "SCLeaveWorldGrantedPacket"),
        (0x1f8, "SCDominionDataPacket"),
        (0x1f9, "SCAccountInfoPacket"),
        (0x1fa, "SCPremiumServiceListPacket"),
        (0x1fb, "SCInstanceVisitCountChangePacket"),
        (0x1fc, "SCListSkillActiveTypsPacket"),
        (0x1fd, "SCAccountWarnedPacket"),
        (0x1fe, "SCZoneGroupStateScorePacket"),
        (0x1ff, "SCReportBadUserDataPacket"),
        (0x200, "SCGamePointInitedPacket"),
        (0x201, "SCAddCharacterPStatPacket"),
        (0x202, "SCGimmicksRemovedPacket"),
        (0x203, "SCSlaveEquipmentChangedPacket"),
        (0x204, "SCUnitStatePacket"),
        (0x205, "SCIncreasedFavoritePortalLimitPacket"),
        (0x206, "SCCrimeTrialStatsPacket"),
        (0x207, "SCBattleFieldRecordUpdatedPacket"),
        (0x208, "SCExpeditionSummonSuggestPacket"),
        (0x209, "SCICSCashPointPacket"),
        (0x20a, "SCMailListPacket"),
        (0x20b, "SCExpeditionInvitationPacket"),
        (0x20c, "SCZoneGroupStateStartPacket"),
        (0x20d, "SCLeaveWorldCanceledPacket"),
        (0x20e, "SCDepartureServerPassportPacket"),
        (0x20f, "SCLeftTimeNoticePacket"),
        (0x210, "SCDoodadsCreatedPacket"),
        (0x211, "SCHouseSetForSalePacket"),
        (0x212, "SCExpeditionListPacket"),
        (0x213, "SCFactionOwnerChangedPacket"),
        (0x214, "SCUiMessageNoticePacket"),
        (0x215, "SCCountTotalReportBadUser"),
        (0x216, "SCCharacterBoundPacket"),
        (0x217, "SCAddActionPointPacket"),
        (0x218, "SCUnitBountyMoneyPacket"),
        (0x219, "SCAuctionSearchedPacket"),
        (0x21a, "SCSecondPassChangedPacket"),
        (0x21b, "SCUnitExpeditionChangedPacket"),
        (0x21c, "SCSkillControllerStatePacket"),
        (0x21d, "SCBlockedUsersPacket"),
        (0x21e, "SCExpeditionRecruitmentDelPacket"),
        (0x21f, "SCHighAbilityActivedPacket"),
        (0x220, "SCNationalTaxratePacket"),
        (0x221, "SCFactionRetryRenamePacket"),
        (0x222, "SCJoinedChatChannelPacket"),
        (0x223, "SCDepartureServerGrantedPacket"),
        (0x224, "SCRankRewardMailPacket"),
        (0x225, "SCResidentServicePointPacket"),
        (0x226, "SCRequestQuizPacket"),
        (0x227, "SCGimmickResetJointsPacket"),
        (0x228, "SCHeroCandidateListPacket"),
        (0x229, "SCTaxItemConfig2Packet"),
        (0x22a, "SCDuelEndedPacket"),
        (0x22b, "SCResetHeirSkillPacket"),
        (0x22c, "SCFactionIndependencePacket"),
        (0x22d, "SCCraftFailedPacket"),
        (0x22e, "SCICSSyncGoods"),
        (0x22f, "SCSiegeMemberPacket"),
        (0x230, "SCNationMemberCountListPacket"),
        (0x231, "SCChangeJurySentenceCountPacket"),
        (0x232, "SCSpecialtyCurrentPacket"),
        (0x233, "SCRaceResultPacket"),
        (0x234, "SCTeamOwnerChangedPacket"),
        (0x235, "SCUnitHealedPacket"),
        (0x236, "SCCreateCharacterResponsePacket"),
        (0x237, "SCTeamPingPosPacket"),
        (0x238, "SCHouseBuildProgressPacket"),
        (0x239, "SCResidentBalanceInfoPacket"),
        (0x23a, "SCAchievementChangedPacket"),
        (0x23b, "SCZoneGroupStateEndPacket"),
        (0x23c, "SCBombUpdatedPacket"),
        (0x23d, "SCScheduledEventStartedPacket"),
        (0x23e, "SCInstantGameKillstreakPacket"),
        (0x23f, "SCIndunDirectTelPacket"),
        (0x240, "SCLevelChangedPacket"),
        (0x241, "SCShowCommonFarmShapePacket"),
        (0x242, "SCCraftItemNulockPacket"),
        (0x243, "SCDiceValuePacket"),
        (0x244, "SCLootItemFailedPacket"),
        (0x245, "SCTeamDismissedPacket"),
        (0x246, "SCNationMemberListPacket"),
        (0x247, "SCPlotEventPacket"),
        (0x248, "SCReputationRelationsPacket"),
        (0x249, "SCEventEmptyPacket"),
        (0x24a, "SCWorldAABBPacket"),
        (0x24b, "SCRacingConditionPacket"),
        (0x24c, "SCFactionImmigrateToOriginResultPacket"),
        (0x24d, "SCTenProtectStubCallPacket4"),
        (0x24e, "SCWorldRayCastingResultPacket"),
        (0x24f, "SCGamePointChangedPacket"),
        (0x250, "SCExpeditionMemberStatusChangedPacket"),
        (0x251, "SCMateEquipmentExpiredPacket"),
        (0x252, "SCAccountAttendanceAddedPacket"),
        (0x253, "SCSearchListPacket"),
        (0x254, "SCCombatEngagedPacket"),
        (0x255, "SCSlaveRemovedPacket"),
        (0x256, "SCCharacterCreationFailedPacket"),
        (0x257, "SCNationInfoGetPacket"),
        (0x258, "SCResponseUIDataPacket"),
        (0x259, "SCTenprotectStubCall5Packet"),
        (0x25a, "SCFollowAskPacket"),
        (0x25b, "SCBalanceLevelChangedPacket"),
        (0x25c, "SCSlaveEquipmentExpiredPacket"),
        (0x25d, "SCAboxBlessUthstinApplyStatsPacket"),
        (0x25e, "SCHeroCandidateNotificationPacket"),
        (0x25f, "SCZonePermissionChangedPacket"),
        (0x260, "SCExpeditionDescReceivedPacket"),
        (0x261, "SCTargetChangedPacket"),
        (0x262, "SCSkillLearnedPacket"),
        (0x263, "SCLevelRestrictionConfigPacket"),
        (0x264, "SCAuctionBidPacket"),
        (0x265, "SCGimmickGraspedPacket"),
        (0x266, "SCGetSlotCountPacket"),
        (0x267, "SCItemLinkTextForLootPackItemBroadcastPacket"),
        (0x268, "SCDoodadQuestAcceptPacket"),
        (0x269, "SCSchoolOfFishFinderToggledPacket"),
        (0x26a, "SCDisarmamentChangedPacket"),
        (0x26b, "SCSiegeAlertPacket"),
        (0x26c, "SCGmDumpRecordPacket"),
        (0x26d, "SCDoodadCreatedPacket"),
        (0x26e, "SCMySlavePacket"),
        (0x26f, "SCCountTotalMailPacket"),
        (0x270, "SCHighAbilityExpChangedPacket"),
        (0x271, "SCSpecialtyRecordsPacket"),
        (0x272, "SCInviteJuryPacket"),
        (0x273, "SCAskImprisonOrTrialPacket"),
        (0x274, "SCICSGoodListPacket"),
        (0x275, "SCRulingStatusPacket"),
        (0x276, "SCRankerAppearance"),
        (0x277, "SCBlessUthstinInitStatsPacket"),
        (0x278, "SCUpdatePremiumPointPacket"),
        (0x279, "SCGameRuleConfigPacket"),
        (0x27a, "SCDetachFromDoodadPacket"),
        (0x27b, "SCJoinedTeamPacket"),
        (0x27c, "SCQuestListPacket"),
        (0x27d, "SCExpeditionImmgrationRequestPacket"),
        (0x27e, "SCFactionRenameFailedPacket"),
        (0x27f, "SCAddBlockedUserPacket"),
        (0x280, "SCHeroEventStatePacket"),
        (0x281, "SCSpecialtyEventMsgPacket"),
        (0x282, "SCAchievementItemSentPacket"),
        (0x283, "SCConflictZoneStatePacket"),
        (0x284, "SCNpcChatMessagePacket"),
        (0x285, "SCICSMenuListPacket"),
        (0x286, "SCInstantGameEnterMessagesPacket"),
        (0x287, "SCHouseStatePacket"),
        (0x288, "SCProtectFactionPacket"),
        (0x289, "SCHeroScoreUpdatedPacket"),
        (0x28a, "SCFactionRelationExpiredPacket"),
        (0x28b, "SCUserNotesLoadedPacket"),
        (0x28c, "SCNationShowRenameUIPacket"),
        (0x28d, "SCVegetationCutdowningPacket"),
        (0x28e, "SCLootDicePacket"),
        (0x28f, "SCZoneGroupStateBriefingPacket"),
        (0x290, "SCSoldItemListPacket"),
        (0x291, "SCFamilyTitlePacket"),
        (0x292, "SCGmDumpBuyCodePacket"),
        (0x293, "SCICSExchangeRatioPacket"),
        (0x294, "SCGimmickJointsBrokenPacket"),
        (0x295, "SCInstantGameJoinedPacket"),
        (0x296, "SCSystemFactionListPacket"),
        (0x297, "SCPortalSavedPacket"),
        (0x298, "SCAccountAttendancePacket"),
        (0x299, "SCDominionDeletedPacket"),
        (0x29a, "SCGmDumpPStatPacket"),
        (0x29b, "SCResidentMemberInfoPacket"),
        (0x29c, "SCTeamLootingRuleChangedPacket"),
        (0x29d, "SCHeroInfoDeletedPacket"),
        (0x29e, "SCUnitAttachedPacket"),
        (0x29f, "SCLootDiceSummaryPacket"),
        (0x2a0, "SCHouseDemolishedPacket"),
        (0x2a1, "SCGmDumpCharProfilePacket"),
        (0x2a2, "SCDeleteCharacterResponsePacket"),
        (0x2a3, "SCGmDumpCharPacket"),
        (0x2a4, "SCCheckRaceCongestionResponsePacket"),
        (0x2a5, "SCGachaLootPackItemResultPacket"),
        (0x2a6, "SCMailReceiverOpenedPacket"),
        (0x2a7, "SCCharacterDeletedPacket"),
        (0x2a8, "SCSecondPassClearedPacket"),
        (0x2a9, "SCResetDemoCharActionsPacket"),
        (0x2aa, "SCUnitDetachedPacket"),
        (0x2ab, "SCSkillStoppedPacket"),
        (0x2ac, "SCTeamAskHandOverOwnerPacket"),
        (0x2ad, "SCInstantGameKillPacket"),
        (0x2ae, "SCCastingStoppedPacket"),
        (0x2af, "SCInviteCanceledPacket"),
        (0x2b0, "SCDoodadOriginatorPacket"),
        (0x2b1, "SCGmDumpSubStatPacket"),
        (0x2b2, "SCChatFailedPacket"),
        (0x2b3, "SCCharacterGenderAndModelModifiedPacket"),
        (0x2b4, "SCAuctionMessagePacket"),
        (0x2b5, "SCWorldMessagePacket"),
        (0x2b6, "SCGmDumpNpcPacket"),
        (0x2b7, "SCPlotEndedPacket"),
        (0x2b8, "SCInstantGamePickShipCountPacket"),
        (0x2b9, "SCHighAbilityOrderChangedPacket"),
        (0x2ba, "SCUnitEquipmentsChangedPacket"),
        (0x2bb, "SCJuryWaitStatusPacket"),
        (0x2bc, "SCBlessUthstinExtendMaxStatsPacket"),
        (0x2bd, "SCExpeditionMemberListEndPacket"),
        (0x2be, "SCAccountAttributeUpdatedPacket"),
        (0x2bf, "SCFactionRenamedPacket"),
        (0x2c0, "SCDetailedTimeOfDayPacket"),
        (0x2c1, "SCJuryPointChangedPacket"),
        (0x2c2, "SCGachaLootLogListPacket"),
        (0x2c3, "SCDoodadPuzzleScenePacket"),
        (0x2c4, "SCDominionNonPvpStoppedPacket"),
        (0x2c5, "SCAppellationsPacket"),
        (0x2c6, "SCFamilyMemberRemovedPacket"),
        (0x2c7, "SCHeroSeasonInfoPacket"),
        (0x2c8, "SCHouseTradeListPacket"),
        (0x2c9, "SCLootItemTookPacket"),
        (0x2ca, "off_39D15F8C"),
        (0x2cb, "SCDumpCombatStatPacket"),
        (0x2cc, "SCLootDiceNotifyPacket"),
        (0x2cd, "SCTradeLockUpdatePacket"),
        (0x2ce, "SCTelescopeUnitsPacket"),
        (0x2cf, "SCUnitsRemovedPacket"),
        (0x2d0, "SCLoginCharInfoHousePacket"),
        (0x2d1, "SCMyHousePacket"),
        (0x2d2, "SCItemAcquisitionPacket"),
        (0x2d3, "SCSlaveEquipmentFlagsChangedPacket"),
        (
            0x2d4,
            "SCUnitEquipmentsRndAttrUnitModifierAvtivateChangedPacket",
        ),
        (0x2d5, "SCSyncItemLifespanPacket"),
        (0x2d6, "SCChatSpamConfigPacket"),
        (0x2d7, "SCEditCharacterResponsePacket"),
        (0x2d8, "SCFamilyMemberAddedPacket"),
        (0x2d9, "SCTeamBecameRaidteamPacket"),
        (0xfff, "SCGameGuardPacket"),
    ];
}

/// `PPOffsets`
pub mod pp {
    pub const ChangeStatePacket: u16 = 0x000;
    pub const FinishStatePacket: u16 = 0x001;
    pub const FlushMsgsPacket: u16 = 0x002;
    pub const UpdatePhysicsTimePacket: u16 = 0x004;
    pub const BeginUpdateObjPacket: u16 = 0x005;
    pub const EndUpdateObjPacket: u16 = 0x006;
    pub const BeginBindObjPacket: u16 = 0x007;
    pub const EndBindObjPacket: u16 = 0x008;
    pub const UnbindPredictedObjPacket: u16 = 0x009;
    pub const RemoveStaticObjPacket: u16 = 0x00a;
    pub const VoiceDataPacket: u16 = 0x00b;
    pub const UpdateAspectPacket: u16 = 0x00c;
    pub const SetAspectProfilePacket: u16 = 0x00d;
    pub const PartialAspectPacket: u16 = 0x00e;
    pub const SetGameTypePacket: u16 = 0x00f;
    pub const ChangeCVarPacket: u16 = 0x010;
    pub const EntityClassRegistrationPacket: u16 = 0x011;
    pub const PingPacket: u16 = 0x012;
    pub const PongPacket: u16 = 0x013;
    pub const PacketSeqChange: u16 = 0x014;
    pub const FastPingPacket: u16 = 0x015;
    pub const FastPongPacket: u16 = 0x016;

    /// `(opcode, name)` pairs, for logging unknown / not-yet-ported packets.
    pub const NAMES: &[(u16, &str)] = &[
        (0x000, "ChangeStatePacket"),
        (0x001, "FinishStatePacket"),
        (0x002, "FlushMsgsPacket"),
        (0x004, "UpdatePhysicsTimePacket"),
        (0x005, "BeginUpdateObjPacket"),
        (0x006, "EndUpdateObjPacket"),
        (0x007, "BeginBindObjPacket"),
        (0x008, "EndBindObjPacket"),
        (0x009, "UnbindPredictedObjPacket"),
        (0x00a, "RemoveStaticObjPacket"),
        (0x00b, "VoiceDataPacket"),
        (0x00c, "UpdateAspectPacket"),
        (0x00d, "SetAspectProfilePacket"),
        (0x00e, "PartialAspectPacket"),
        (0x00f, "SetGameTypePacket"),
        (0x010, "ChangeCVarPacket"),
        (0x011, "EntityClassRegistrationPacket"),
        (0x012, "PingPacket"),
        (0x013, "PongPacket"),
        (0x014, "PacketSeqChange"),
        (0x015, "FastPingPacket"),
        (0x016, "FastPongPacket"),
    ];
}

/// `GLOffsets`
pub mod gl {
    pub const GLRegisterGameServerPacket: u16 = 0x000;
    pub const GLPlayerEnterPacket: u16 = 0x001;
    pub const GLPlayerReconnectPacket: u16 = 0x002;
    pub const GLRequestInfoPacket: u16 = 0x003;
    pub const GLGameServerLoadPacket: u16 = 0x004;
    pub const GLUpdateCharSlotsPacket: u16 = 0x005;

    /// `(opcode, name)` pairs, for logging unknown / not-yet-ported packets.
    pub const NAMES: &[(u16, &str)] = &[
        (0x000, "GLRegisterGameServerPacket"),
        (0x001, "GLPlayerEnterPacket"),
        (0x002, "GLPlayerReconnectPacket"),
        (0x003, "GLRequestInfoPacket"),
        (0x004, "GLGameServerLoadPacket"),
        (0x005, "GLUpdateCharSlotsPacket"),
    ];
}

/// `LGOffsets`
pub mod lg {
    pub const LGRegisterGameServerPacket: u16 = 0x000;
    pub const LGPlayerEnterPacket: u16 = 0x001;
    pub const LGPlayerReconnectPacket: u16 = 0x002;
    pub const LGRequestInfoPacket: u16 = 0x003;

    /// `(opcode, name)` pairs, for logging unknown / not-yet-ported packets.
    pub const NAMES: &[(u16, &str)] = &[
        (0x000, "LGRegisterGameServerPacket"),
        (0x001, "LGPlayerEnterPacket"),
        (0x002, "LGPlayerReconnectPacket"),
        (0x003, "LGRequestInfoPacket"),
    ];
}

/// Looks up the C# constant name for an opcode in one of the [`NAMES`](cs::NAMES) tables.
pub fn name_of(table: &[(u16, &'static str)], opcode: u16) -> Option<&'static str> {
    table.iter().find(|(op, _)| *op == opcode).map(|(_, n)| *n)
}
